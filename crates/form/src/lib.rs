//! What a secondary window shows, for each platform's native controls.
//!
//! Settings (#142), its Formats page (#144), Activity (#147), Find a Command
//! (#146) and Select by Filter (#47) are windows of the same kind: pages with labeled controls
//! and tables. The workspace describes such a window as a [`Form`]. AppKit,
//! Win32 and the Linux workspace window each draw a form with their own
//! controls and report what the user did as a [`FormEvent`]. The workspace
//! applies the event and answers with a new form, so the window never keeps
//! a state of its own.
//!
//! While the search field of a window with pages holds text, the window
//! shows [`Form::results`] in place of the page. The search field of a
//! window that is one table ([`Form::is_table`]) filters its rows instead
//! ([`Table::matching`]). Both happen in the window; the workspace does not
//! hear of them.
//!
//! A table on a page can have a search field of its own ([`Table::search`]),
//! and a table can be sorted by a click on a column title
//! ([`Table::sortable`]). The workspace keeps that text and that order, so
//! they stay while the user visits another page. The form has every row in
//! its first order, and each window asks [`Table::matching`] which rows to
//! show and in which order.
//!
//! A window with [`Form::assistant`] asks for something in steps, such as New
//! Archive (#1124): each page has one question, the list of pages says what
//! was chosen in each, and the buttons under them go back, on, and do the
//! work. Such a window can have a short form ([`Brief`], #1165): one page
//! with what most people need, and a button to the steps and back.
//!
//! The platform crates that use this one know neither the archive core nor
//! egui. Its only dependency wipes a password that was typed into a window.

use std::cmp::Reverse;
use std::path::PathBuf;
use std::sync::Arc;

use zeroize::Zeroizing;

/// A window's contents.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Form {
    pub title: String,
    /// What the pages are about, for a system that names the window after
    /// its page. The others have it in the title.
    pub subtitle: String,
    /// More than one page gets a list of pages beside the contents.
    pub pages: Vec<Page>,
    /// The page on screen.
    pub page: usize,
    /// What the empty search field says.
    pub search_hint: String,
    /// The command of the button that Return presses, for a window that
    /// exists to choose something. Otherwise the default button closes it.
    pub accept: Option<Accept>,
    /// The pages are the steps of an assistant.
    pub assistant: Option<Assistant>,
    /// How many events with a typed text ([`FormEvent::is_text`]) the
    /// workspace had applied when it made this form. A window that has sent
    /// more since then shows texts that this form does not know, and keeps
    /// them.
    pub edits: u64,
}

/// The default button of a window that chooses a row of its table.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Accept {
    pub title: String,
    /// The table's button it stands for, by [`TableButton::key`].
    pub button: u16,
}

/// The buttons under the steps of an assistant. Back and the button that
/// goes on open another page ([`FormEvent::Page`]); the window knows from
/// [`Form::page`] which of them it has.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Assistant {
    /// Beside the buttons: why the work cannot start, or what goes on.
    pub status: String,
    /// The titles of the buttons.
    pub back: String,
    pub forward: String,
    pub finish: String,
    /// The work can start now, from any page ([`FormEvent::Finish`]). On the
    /// last page this is the default button; on the others it is the one
    /// that goes on.
    pub can_finish: bool,
    /// The work is about to start with the answers as they are. The window
    /// keeps them: no page can be opened or changed, and only Cancel works.
    pub locked: bool,
    /// Return in the text field of the first row presses the button of the
    /// second one. It neither goes on nor starts the work.
    pub enter: Option<(u16, u16)>,
    /// One page for people who do not want to go through the steps.
    pub brief: Option<Brief>,
}

/// The short form of an assistant (#1165): one page with the rows that most
/// people need, in place of the steps. It asks about the same work as the
/// steps, and its rows have the same keys, so an answer in one is an answer in
/// the other. The buttons are the one to the steps, the one that starts the
/// work, which is the default button from every row, and Cancel.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Brief {
    /// The window shows this page. Otherwise it shows the steps, with the way
    /// back to this page.
    pub shown: bool,
    /// The row where the keyboard starts, with its whole text selected.
    pub focus: u16,
    /// What was chosen in the steps and this page does not show, in one
    /// sentence, or nothing. A row of the page has it for the eye. The window
    /// gives it to a screen reader when the page opens, and again when it is
    /// another one.
    pub notice: String,
    /// The titles of the buttons: to the steps, and back from them
    /// ([`FormEvent::Detail`]). Without steps there is no such button, and
    /// `more` is empty.
    pub more: String,
    pub fewer: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Page {
    pub title: String,
    /// An SF Symbols name, for the macOS list of pages.
    pub symbol: &'static str,
    /// What was chosen on this page, in a few words, under its name in the
    /// list. Only an assistant has it.
    pub state: String,
    /// The question of the page, over its rows. Only an assistant has it.
    pub question: String,
    pub rows: Vec<Row>,
}

/// Appearance of the installed archive types in the system file manager.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveIconStyle {
    Documents,
    ZippedFolders,
}

/// One setting: its label, its control and one line that says what it does.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Row {
    /// Names the row in events. Unique in the form and never shown.
    pub key: u16,
    pub label: String,
    /// The effect of the setting, under its control.
    pub detail: String,
    /// Other words a user may search for.
    pub keywords: &'static [&'static str],
    /// For an archive icon picker, the styles in menu order. Choices with
    /// no matching entry (checking, unavailable or mixed) have no sample.
    pub icon_choices: Option<&'static [ArchiveIconStyle]>,
    pub enabled: bool,
    pub control: Control,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Control {
    /// A heading over the rows that follow it.
    Heading,
    /// A check box or a switch. Its title is the row's label.
    Toggle(bool),
    Choice {
        options: Vec<String>,
        selected: usize,
    },
    /// A button that carries `title`.
    Button {
        title: String,
    },
    /// One line of text.
    Text {
        value: String,
        hint: String,
        /// Whether each change of the text is an event, for a text whose
        /// effect is on screen while it is typed. Otherwise the event comes
        /// when the user ends the editing.
        live: bool,
    },
    Table(Table),
    /// One of a few choices, all of them on screen.
    Radio {
        options: Vec<RadioOption>,
        selected: Option<usize>,
    },
    /// A slider with a stop for each of `stops`. The name of the selected
    /// one is beside the row's label.
    Scale {
        stops: Vec<String>,
        selected: usize,
        /// What the first and the last stop mean, at the ends.
        ends: [String; 2],
    },
    /// The title of rows that few people need. It shows or hides them:
    /// [`FormEvent::Toggle`].
    Disclosure(bool),
    /// The row's label is a text to read. The button is a way out of what it
    /// says.
    Note {
        warning: bool,
        button: Option<String>,
    },
    NewPassword(NewPassword),
}

/// A choice with one line that says what it means.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RadioOption {
    pub title: String,
    pub detail: String,
    pub enabled: bool,
}

/// Two fields for a new password and its repetition. They belong to the
/// system. The form never has what is in them, and the window tells only
/// what [`PasswordEntry`] says. A window without such fields has a button in
/// their place ([`FormEvent::Press`]), and the workspace asks in a prompt of
/// the system.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NewPassword {
    /// The names of the two fields.
    pub field: String,
    pub repeat: String,
    /// The check box that shows what is typed.
    pub reveal: String,
    /// The button that fills in a suggestion.
    pub suggest: String,
    /// The line under the fields, once both have a text.
    pub matching: String,
    pub differing: String,
    /// The button in a window without fields.
    pub button: String,
    /// What makes a suggestion.
    pub suggestion: Suggestion,
    /// Gives the password that both fields had, for a window that opens
    /// again. A field that is made new starts with it.
    pub entered: Suggestion,
}

/// Makes a password to suggest.
#[derive(Clone)]
pub struct Suggestion(Arc<dyn Fn() -> Option<Secret> + Send + Sync>);

impl Suggestion {
    pub fn new(make: impl Fn() -> Option<Secret> + Send + Sync + 'static) -> Self {
        Self(Arc::new(make))
    }

    /// None when the system has no random numbers.
    pub fn make(&self) -> Option<Secret> {
        (self.0)()
    }
}

impl Default for Suggestion {
    fn default() -> Self {
        Self::new(|| None)
    }
}

impl std::fmt::Debug for Suggestion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Suggestion")
    }
}

/// One is as good as the other, so a form is not another form because of it.
impl PartialEq for Suggestion {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for Suggestion {}

/// A typed password on its way to the workspace. It is wiped when it is
/// dropped, and never printed.
#[derive(Clone, Eq, PartialEq)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(text: String) -> Self {
        Self(Zeroizing::new(text))
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    pub fn into_text(self) -> Zeroizing<String> {
        self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// What the two fields of a [`NewPassword`] have.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PasswordEntry {
    Empty,
    /// The repetition is not the same, or not there yet.
    Differs,
    Same(Secret),
}

impl PasswordEntry {
    pub fn of(password: String, repetition: String) -> Self {
        let (password, repetition) = (Secret::new(password), Secret::new(repetition));
        if password != repetition {
            Self::Differs
        } else if password.text().is_empty() {
            Self::Empty
        } else {
            Self::Same(password)
        }
    }

    /// The line under the fields.
    pub fn line<'a>(&self, fields: &'a NewPassword) -> &'a str {
        match self {
            Self::Empty => "",
            Self::Differs => &fields.differing,
            Self::Same(_) => &fields.matching,
        }
    }
}

/// A list with columns, an optional filter, the selected row's full text and
/// buttons.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Table {
    /// One untitled column makes a plain list.
    pub columns: Vec<Column>,
    /// Every row, in the order the list has before the user sorts it.
    pub rows: Vec<TableRow>,
    /// Whether a click on a column title sorts the rows
    /// ([`FormEvent::Sort`]).
    pub sortable: bool,
    /// The order the user chose. None is the order of `rows`.
    pub order: Option<Order>,
    /// The table's own search field, over the list. A window that is one
    /// table has a field already.
    pub search: Option<Search>,
    /// The selected row, by its position in `rows`.
    pub selected: Option<usize>,
    /// Choices that narrow the list, beside the search field or over the
    /// table. `rows` holds only the rows that pass the active one.
    pub filters: Vec<String>,
    pub filter: usize,
    /// Whether the table has check boxes: [`TableRow::checked`] is shown.
    pub checkable: bool,
    pub buttons: Vec<TableButton>,
    /// What an empty list says.
    pub empty: String,
    /// Whether the selected row's `detail` has a text field under the list.
    pub shows_detail: bool,
    /// The list has few rows, so it takes less height than others where it
    /// shares its page. The last list of a page takes what is left.
    pub short: bool,
    /// The button that the Delete key presses.
    pub delete: Option<u16>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Column {
    pub title: String,
    /// Share of the table's width, in percent.
    pub width: u8,
    /// Texts that say a cell has no value, such as "None". The order puts
    /// them last, as it does an empty cell.
    pub blanks: &'static [&'static str],
}

/// The column that a table is sorted by.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Order {
    /// The position in [`Table::columns`].
    pub column: usize,
    pub descending: bool,
}

impl Order {
    /// The order that a click on the title of `column` asks for, in a list
    /// with the order `before`: a second click turns the order around.
    pub fn after_click(before: Option<Self>, column: usize) -> Self {
        Self {
            column,
            descending: before.is_some_and(|order| order.column == column && !order.descending),
        }
    }
}

/// The search field of a table on a page.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Search {
    /// What the empty field says, and its name for a screen reader.
    pub hint: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TableRow {
    /// Names the row in events, independent of its position.
    pub key: u32,
    pub cells: Vec<String>,
    pub checked: bool,
    /// The complete text of the row: a report or a description.
    pub detail: String,
    /// Other words a user may search for.
    pub keywords: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TableButton {
    pub key: u16,
    pub title: String,
    pub enabled: bool,
}

/// What the user did. Rows are named by their keys, so an event stays right
/// when the form changed meanwhile.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FormEvent {
    Page(usize),
    Toggle {
        row: u16,
        on: bool,
    },
    Choose {
        row: u16,
        option: usize,
    },
    Press {
        row: u16,
    },
    Edit {
        row: u16,
        text: String,
    },
    /// The selected row of the table in `row`, by [`TableRow::key`].
    Select {
        row: u16,
        item: Option<u32>,
    },
    Check {
        row: u16,
        item: u32,
        on: bool,
    },
    Filter {
        row: u16,
        filter: usize,
    },
    /// A click on a column title of the table in `row`.
    Sort {
        row: u16,
        order: Order,
    },
    /// The text in the table's own search field, after each change.
    Search {
        row: u16,
        text: String,
    },
    /// A button of the table in `row`, with the row selected at that moment.
    TableButton {
        row: u16,
        button: u16,
        item: Option<u32>,
    },
    /// The user typed in the fields of a [`NewPassword`].
    Password {
        row: u16,
        entry: PasswordEntry,
    },
    /// Files were dropped on an assistant.
    Files(Vec<PathBuf>),
    /// The button of an assistant that starts the work.
    Finish,
    /// Show the steps of an assistant, or its [`Brief`] again.
    Detail(bool),
    Closed,
}

impl FormEvent {
    /// Whether the event has a text that the user typed, which
    /// [`Form::edits`] counts.
    pub fn is_text(&self) -> bool {
        matches!(self, Self::Edit { .. } | Self::Search { .. })
    }
}

/// Where a search found something.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Hit {
    pub page: usize,
    /// The row's position on the page.
    pub row: usize,
}

impl Form {
    /// The rows that match every word of `query`, the closest ones first:
    /// a label that starts with the query, then a label with every word,
    /// then the rest. An empty query finds nothing.
    ///
    /// A row matches through its label, its line of explanation, its
    /// keywords, its options and the title of its page.
    pub fn search(&self, query: &str) -> Vec<Hit> {
        let words = words(query);
        if words.is_empty() {
            return Vec::new();
        }
        let start = words.join(" ");
        let mut hits: Vec<(u8, Hit)> = Vec::new();
        for (page_index, page) in self.pages.iter().enumerate() {
            for (row_index, row) in page.rows.iter().enumerate() {
                if matches!(row.control, Control::Heading) {
                    continue;
                }
                let label = fold(&row.label);
                let rank = if label.starts_with(&start) {
                    0
                } else if words.iter().all(|word| label.contains(word)) {
                    1
                } else if words.iter().all(|word| row.mentions(word, &label, page)) {
                    2
                } else {
                    continue;
                };
                hits.push((
                    rank,
                    Hit {
                        page: page_index,
                        row: row_index,
                    },
                ));
            }
        }
        // Stable: equal matches keep the order of the window.
        hits.sort_by_key(|(rank, _)| *rank);
        hits.into_iter().map(|(_, hit)| hit).collect()
    }

    /// The rows that match `query`, each group under its page's title.
    pub fn results(&self, query: &str) -> Page {
        let mut rows: Vec<Row> = Vec::new();
        let hits = self.search(query);
        for (index, page) in self.pages.iter().enumerate() {
            let mut found = hits.iter().filter(|hit| hit.page == index).peekable();
            if found.peek().is_some() {
                rows.push(Row::heading(&page.title));
            }
            rows.extend(found.map(|hit| page.rows[hit.row].clone()));
        }
        if rows.is_empty() {
            rows.push(Row::heading(&format!(
                "No setting matches “{}”.",
                query.trim()
            )));
        }
        Page {
            title: "Search results".into(),
            symbol: "magnifyingglass",
            rows,
            ..Page::default()
        }
    }

    /// The short form, while the window shows it.
    pub fn brief(&self) -> Option<&Brief> {
        let brief = self.assistant.as_ref()?.brief.as_ref();
        brief.filter(|brief| brief.shown)
    }

    /// On the first page, Back switches forms instead of changing steps.
    pub fn detail_button(&self) -> Option<(&str, bool)> {
        if self.page != 0 {
            return None;
        }
        let brief = self.assistant.as_ref()?.brief.as_ref()?;
        let title = if brief.shown {
            &brief.more
        } else {
            &brief.fewer
        };
        (!title.is_empty()).then_some((title, brief.shown))
    }

    /// The status spoken on entering a page and when the answers change.
    pub fn spoken_status(&self) -> String {
        let status = self.assistant.as_ref().map_or("", |it| it.status.as_str());
        let notice = self.brief().map_or("", |it| it.notice.as_str());
        if status.is_empty() || notice.starts_with(status) {
            notice.into()
        } else if notice.is_empty() {
            status.into()
        } else {
            format!("{status} {notice}")
        }
    }

    /// The pages always belong to the visible form, even when two forms
    /// share keys. Only the visible control can answer a lookup.
    pub fn current(&self) -> Option<&Page> {
        self.pages.get(self.page)
    }

    pub fn row(&self, key: u16) -> Option<&Row> {
        self.pages
            .iter()
            .flat_map(|page| &page.rows)
            .find(|row| row.key == key)
    }

    /// The last page and the short form go directly to the final action.
    pub fn next_page(&self) -> Option<usize> {
        Some(self.page + 1).filter(|next| *next < self.pages.len())
    }

    /// Return in a text or password field first commits its value. This
    /// is the additional action, if any, for the current assistant step.
    pub fn return_in_field(&self, key: u16) -> Option<FormEvent> {
        let assistant = self.assistant.as_ref().filter(|a| !a.locked)?;
        if let Some((field, row)) = assistant.enter
            && field == key
        {
            return Some(FormEvent::Press { row });
        }
        self.next_page()
            .map(FormEvent::Page)
            .or_else(|| assistant.can_finish.then_some(FormEvent::Finish))
    }

    /// Whether the text of the row with `key` counts while it is typed.
    pub fn is_live(&self, key: u16) -> bool {
        self.row(key)
            .is_some_and(|row| matches!(row.control, Control::Text { live: true, .. }))
    }

    /// Whether the window is one table, whose search field filters it.
    pub fn is_table(&self) -> bool {
        matches!(
            self.pages.as_slice(),
            [Page { rows, .. }] if matches!(rows.as_slice(), [Row { control: Control::Table(_), .. }])
        )
    }
}

impl Row {
    /// A heading. It has no events, so its key is never used.
    pub fn heading(label: &str) -> Self {
        Self {
            key: u16::MAX,
            label: label.into(),
            detail: String::new(),
            keywords: &[],
            icon_choices: None,
            enabled: true,
            control: Control::Heading,
        }
    }

    fn mentions(&self, word: &str, label: &str, page: &Page) -> bool {
        label.contains(word)
            || fold(&self.detail).contains(word)
            || fold(&page.title).contains(word)
            || self
                .keywords
                .iter()
                .any(|keyword| fold(keyword).contains(word))
            || match &self.control {
                Control::Choice { options, .. } => {
                    options.iter().any(|option| fold(option).contains(word))
                }
                Control::Button { title } => fold(title).contains(word),
                Control::Table(table) => {
                    table
                        .buttons
                        .iter()
                        .any(|button| fold(&button.title).contains(word))
                        || table.rows.iter().any(|row| row.matches(&[word.to_owned()]))
                }
                Control::Text { value, .. } => fold(value).contains(word),
                Control::Radio { options, .. } => options
                    .iter()
                    .any(|option| fold(&option.title).contains(word)),
                Control::Note { button, .. } => button
                    .as_ref()
                    .is_some_and(|title| fold(title).contains(word)),
                Control::Heading
                | Control::Toggle(_)
                | Control::Disclosure(_)
                | Control::Scale { .. }
                | Control::NewPassword(_) => false,
            }
    }
}

impl Table {
    /// Positions of the rows that match every word of `query`, in the order
    /// the user chose; all of them for an empty query.
    ///
    /// A word finds an extension with and without its dot: ".xz" and "xz"
    /// find the same rows.
    pub fn matching(&self, query: &str) -> Vec<usize> {
        let query = TableQuery::new(query);
        let mut shown: Vec<usize> = (0..self.rows.len())
            .filter(|&index| query.finds(&self.rows[index]))
            .collect();
        if let Some(order) = self.order {
            self.sort(&mut shown, order);
        }
        shown
    }

    /// Put `shown` in `order`. Rows with equal cells keep their order, and
    /// rows without a value come last in both directions.
    fn sort(&self, shown: &mut [usize], order: Order) {
        let blanks = self
            .columns
            .get(order.column)
            .map_or(&[][..], |column| column.blanks);
        shown.sort_by_cached_key(|&index| {
            let cell = self.rows[index].cells.get(order.column);
            let cell = cell.map_or("", |cell| cell.trim());
            let value = (!cell.is_empty() && !blanks.contains(&cell)).then(|| sort_key(cell));
            match value {
                Some(value) if order.descending => (false, Err(Reverse(value))),
                Some(value) => (false, Ok(value)),
                None => (true, Ok(Vec::new())),
            }
        });
    }

    /// The order that a click on the title of `column` asks for.
    pub fn order_after_click(&self, column: usize) -> Order {
        Order::after_click(self.order, column)
    }

    /// The order in words, for a screen reader whose system does not say it.
    pub fn order_name(&self) -> Option<String> {
        let order = self.order?;
        let title = &self.columns.get(order.column)?.title;
        let direction = if order.descending {
            "descending"
        } else {
            "ascending"
        };
        Some(format!("sorted by {title}, {direction}"))
    }

    /// The selected row.
    pub fn selection(&self) -> Option<&TableRow> {
        self.rows.get(self.selected?)
    }
}

/// A character of a text as the order compares it, or a whole number: that
/// has the place of a digit, then the count of its digits without the zeros
/// before them, and those digits.
type SortPart = (char, usize, String);

/// `text` without case, where a number compares by its value.
fn sort_key(text: &str) -> Vec<SortPart> {
    let text: String = text.chars().flat_map(char::to_lowercase).collect();
    let mut parts = Vec::new();
    let mut rest = text.as_str();
    while let Some(first) = rest.chars().next() {
        let number = rest
            .find(|character: char| !character.is_ascii_digit())
            .unwrap_or(rest.len());
        if number == 0 {
            parts.push((first, 0, String::new()));
            rest = &rest[first.len_utf8()..];
        } else {
            let value = rest[..number].trim_start_matches('0');
            parts.push(('0', value.len(), value.to_owned()));
            rest = &rest[number..];
        }
    }
    parts
}

/// The text of a search field of a table, for rows that it finds before a
/// table has them.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TableQuery(Vec<String>);

impl TableQuery {
    pub fn new(query: &str) -> Self {
        let words = words(query).into_iter();
        Self(
            words
                .map(|word| match word.strip_prefix('.') {
                    Some(rest) if !rest.is_empty() => rest.to_owned(),
                    _ => word,
                })
                .collect(),
        )
    }

    pub fn finds(&self, row: &TableRow) -> bool {
        row.matches(&self.0)
    }
}

impl TableRow {
    fn matches(&self, words: &[String]) -> bool {
        words.iter().all(|word| {
            self.cells.iter().any(|cell| fold(cell).contains(word))
                || fold(&self.keywords).contains(word)
        })
    }
}

/// `query` as the folded words a search compares.
fn words(query: &str) -> Vec<String> {
    fold(query).split_whitespace().map(str::to_owned).collect()
}

/// Without case, and without the ellipsis and the access key marks of a
/// title, so "save as" finds "Save &As…".
fn fold(text: &str) -> String {
    text.chars()
        .filter(|character| !matches!(character, '…' | '&'))
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: u16, label: &str, control: Control) -> Row {
        Row {
            key,
            label: label.into(),
            detail: String::new(),
            keywords: &[],
            icon_choices: None,
            enabled: true,
            control,
        }
    }

    fn form() -> Form {
        let mut theme = row(
            1,
            "Appearance",
            Control::Choice {
                options: vec!["System".into(), "Dark".into()],
                selected: 0,
            },
        );
        theme.keywords = &["theme", "night"];
        let mut hidden = row(2, "Show hidden files", Control::Toggle(false));
        hidden.detail = "Lists names that start with a dot.".into();
        Form {
            title: "Settings".into(),
            pages: vec![
                Page {
                    title: "General".into(),
                    symbol: "gearshape",
                    rows: vec![row(0, "Files", Control::Heading), theme, hidden],
                    ..Page::default()
                },
                Page {
                    title: "Extracting".into(),
                    symbol: "tray",
                    rows: vec![row(3, "Files with a download mark", Control::Toggle(true))],
                    ..Page::default()
                },
            ],
            ..Form::default()
        }
    }

    fn keys(form: &Form, query: &str) -> Vec<u16> {
        form.search(query)
            .into_iter()
            .map(|hit| form.pages[hit.page].rows[hit.row].key)
            .collect()
    }

    #[test]
    fn search_finds_a_setting_by_name_synonym_option_page_and_explanation() {
        let form = form();
        assert_eq!(keys(&form, "appear"), [1]);
        assert_eq!(keys(&form, "THEME"), [1], "a synonym");
        assert_eq!(keys(&form, "dark"), [1], "an option");
        assert_eq!(keys(&form, "dot"), [2], "the explanation");
        assert_eq!(keys(&form, "extracting"), [3], "the page");
        assert_eq!(keys(&form, "general night"), [1], "words in any place");
        assert!(keys(&form, "nothing here").is_empty());
        assert!(keys(&form, "  ").is_empty());
    }

    #[test]
    fn search_puts_labels_first_and_leaves_headings_out() {
        assert_eq!(keys(&form(), "files"), [3, 2], "starts with, then contains");
    }

    #[test]
    fn results_show_the_rows_under_the_titles_of_their_pages() {
        let labels = |query| -> Vec<String> {
            let page = form().results(query);
            page.rows.into_iter().map(|row| row.label).collect()
        };
        assert_eq!(
            labels("files"),
            [
                "General",
                "Show hidden files",
                "Extracting",
                "Files with a download mark"
            ]
        );
        assert_eq!(
            labels(" nothing here "),
            ["No setting matches “nothing here”."]
        );
    }

    #[test]
    fn a_table_is_filtered_by_cells_and_keywords() {
        let table = Table {
            rows: [("Save &As…", "export"), ("Open", "browse")]
                .into_iter()
                .zip(0..)
                .map(|((title, keywords), key)| TableRow {
                    key,
                    cells: vec![title.into(), "File".into()],
                    keywords: keywords.into(),
                    ..TableRow::default()
                })
                .collect(),
            ..Table::default()
        };
        assert_eq!(table.matching(""), [0, 1]);
        assert_eq!(table.matching("save as"), [0], "marks are ignored");
        assert_eq!(table.matching("file bro"), [1], "keywords count");
        assert!(table.matching("save open").is_empty(), "every word");
    }

    /// A list like Settings > Formats.
    fn formats() -> Table {
        let row = |key, cells: [&str; 3], keywords: &str| TableRow {
            key,
            cells: cells.map(str::to_owned).to_vec(),
            keywords: keywords.into(),
            ..TableRow::default()
        };
        let column = |title: &str, blanks| Column {
            title: title.into(),
            blanks,
            ..Column::default()
        };
        Table {
            columns: vec![
                column("Format", &[]),
                column("Extensions", &[]),
                column("Opens With", &["None"]),
            ],
            rows: vec![
                row(1, ["ZIP", ".zip, .zipx, .jar", "ArcForge"], "pkzip"),
                row(2, ["RAR 10", ".rar", "None"], ""),
                row(3, ["rar 9", ".r00", "Another"], ""),
                row(4, ["XZ", ".xz, .txz", "arcforge"], "lzma2"),
                row(5, ["Raw stream", "", "None"], "deflate"),
            ],
            sortable: true,
            ..Table::default()
        }
    }

    fn sorted(table: &mut Table, column: usize, descending: bool) -> Vec<u32> {
        table.order = Some(Order { column, descending });
        let shown = table.matching("");
        shown.iter().map(|&at| table.rows[at].key).collect()
    }

    #[test]
    fn a_table_keeps_its_first_order_until_a_title_is_clicked() {
        let mut table = formats();
        assert_eq!(table.matching(""), [0, 1, 2, 3, 4]);
        let first = table.order_after_click(1);
        assert_eq!((first.column, first.descending), (1, false));
        table.order = Some(first);
        let second = table.order_after_click(1);
        assert_eq!((second.column, second.descending), (1, true));
        table.order = Some(second);
        let third = table.order_after_click(1);
        assert_eq!((third.column, third.descending), (1, false));
        let other = table.order_after_click(2);
        assert_eq!((other.column, other.descending), (2, false));
    }

    #[test]
    fn an_order_ignores_case_and_compares_numbers_by_value() {
        let mut table = formats();
        assert_eq!(sorted(&mut table, 0, false), [3, 2, 5, 4, 1]);
        assert_eq!(sorted(&mut table, 0, true), [1, 4, 5, 2, 3]);
        let order = |texts: [&str; 2]| sort_key(texts[0]).cmp(&sort_key(texts[1]));
        for smaller in [
            ["v2", "v10"],
            ["v1.9", "v1.10"],
            ["7z", "ACE"],
            ["v002", "v3"],
            ["part 9", "part 99999999999999999999999"],
            ["ab", "abc"],
            ["QCOW disk image", "QCOW2 disk image"],
            ["file.txt", "file2.txt"],
            ["file2", "files"],
        ] {
            assert_eq!(order(smaller), std::cmp::Ordering::Less, "{smaller:?}");
        }
    }

    #[test]
    fn rows_without_a_value_come_last_in_both_directions() {
        let mut table = formats();
        assert_eq!(sorted(&mut table, 1, false), [3, 2, 4, 1, 5]);
        assert_eq!(sorted(&mut table, 1, true), [1, 4, 2, 3, 5]);
        // "None" is not a name, and equal cells keep their first order.
        assert_eq!(sorted(&mut table, 2, false), [3, 1, 4, 2, 5]);
        assert_eq!(sorted(&mut table, 2, true), [1, 4, 3, 2, 5]);
        // A column that is not there sorts nothing.
        assert_eq!(sorted(&mut table, 9, false), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_search_finds_extensions_with_and_without_the_dot() {
        let mut table = formats();
        for (query, found) in [
            ("xz", &[3][..]),
            (".xz", &[3]),
            (".XZ", &[3]),
            ("jar", &[0]),
            (".jar", &[0]),
            ("lzma2", &[3]),
            ("pkzip .zipx", &[0]),
            ("another", &[2]),
            ("arcforge", &[0, 3]),
            (".", &[0, 1, 2, 3]),
        ] {
            assert_eq!(table.matching(query), found, "{query}");
        }
        table.order = Some(Order {
            column: 0,
            descending: false,
        });
        assert_eq!(table.matching("arcforge"), [3, 0], "found rows are sorted");
    }

    #[test]
    fn the_order_has_a_name_for_screen_readers() {
        let mut table = formats();
        assert_eq!(table.order_name(), None);
        table.order = Some(table.order_after_click(1));
        assert_eq!(
            table.order_name().unwrap(),
            "sorted by Extensions, ascending"
        );
        table.order = Some(table.order_after_click(1));
        assert_eq!(
            table.order_name().unwrap(),
            "sorted by Extensions, descending"
        );
    }

    #[test]
    fn a_window_with_one_table_is_a_table_window() {
        let mut window = form();
        assert!(!window.is_table());
        window.pages = vec![Page {
            title: "Activity".into(),
            symbol: "",
            rows: vec![row(9, "Activity", Control::Table(Table::default()))],
            ..Page::default()
        }];
        assert!(window.is_table());
    }

    #[test]
    fn an_assistant_goes_on_to_the_last_page_and_no_further() {
        let mut form = form();
        assert_eq!(form.next_page(), Some(1));
        form.page = 1;
        assert_eq!(form.next_page(), None);
    }

    #[test]
    fn return_in_a_field_saves_a_preset_advances_or_finishes_an_unlocked_assistant() {
        let mut form = form();
        assert_eq!(form.return_in_field(7), None);
        form.assistant = Some(Assistant {
            enter: Some((7, 8)),
            ..Assistant::default()
        });
        assert_eq!(form.return_in_field(7), Some(FormEvent::Press { row: 8 }));
        assert_eq!(form.return_in_field(9), Some(FormEvent::Page(1)));
        form.page = 1;
        assert_eq!(form.return_in_field(9), None);
        form.assistant.as_mut().unwrap().can_finish = true;
        assert_eq!(form.return_in_field(9), Some(FormEvent::Finish));
        form.assistant.as_mut().unwrap().locked = true;
        assert_eq!(form.return_in_field(9), None);
        assert_eq!(form.return_in_field(7), None);
    }

    #[test]
    fn a_new_password_counts_only_when_it_was_typed_twice() {
        let entry = |password: &str, repetition: &str| {
            PasswordEntry::of(password.to_owned(), repetition.to_owned())
        };
        let fields = NewPassword {
            matching: "same".into(),
            differing: "other".into(),
            ..NewPassword::default()
        };
        for (typed, repeated, line) in [
            ("", "", ""),
            ("a", "", "other"),
            ("", "a", "other"),
            ("abc", "abd", "other"),
            ("abc", "abc ", "other"),
            ("abc", "abc", "same"),
            (" ", " ", "same"),
        ] {
            assert_eq!(entry(typed, repeated).line(&fields), line, "{typed:?}");
        }
        let PasswordEntry::Same(secret) = entry("tree frog", "tree frog") else {
            panic!("both are the same");
        };
        assert_eq!(secret.text(), "tree frog");
    }

    #[test]
    fn a_password_is_never_printed() {
        let event = FormEvent::Password {
            row: 7,
            entry: PasswordEntry::of("tree frog".into(), "tree frog".into()),
        };
        let printed = format!("{event:?}");
        assert!(!printed.contains("tree"), "{printed}");
        assert!(!event.is_text(), "the form does not answer it");
    }

    /// The short form and a step have the same question with another control.
    #[test]
    fn the_page_on_screen_is_the_short_form_while_it_is_shown() {
        const PURPOSE: u16 = 1;
        let purposes = Control::Choice {
            options: vec!["Send it to anyone".into(), "As small as possible".into()],
            selected: 0,
        };
        let mut form = form();
        form.assistant = Some(Assistant {
            brief: Some(Brief {
                shown: true,
                focus: PURPOSE,
                more: "More Options".into(),
                fewer: "Fewer Options".into(),
                ..Brief::default()
            }),
            ..Assistant::default()
        });
        let steps = std::mem::replace(
            &mut form.pages,
            vec![Page {
                title: "New Archive".into(),
                rows: vec![row(PURPOSE, "What is the archive for?", purposes.clone())],
                ..Page::default()
            }],
        );
        assert_eq!(form.detail_button(), Some(("More Options", true)));
        assert_eq!(form.current().unwrap().title, "New Archive");
        assert_eq!(form.row(PURPOSE).unwrap().control, purposes);
        assert_eq!(form.row(3), None, "a row of a step is not on screen");
        assert_eq!(form.next_page(), None, "it goes on to no step");

        let brief = form.assistant.as_mut().unwrap().brief.as_mut();
        brief.unwrap().shown = false;
        form.pages = steps;
        assert_eq!(form.detail_button(), Some(("Fewer Options", false)));
        assert_eq!(form.brief(), None);
        assert_eq!(form.current().unwrap().title, "General");
        assert_eq!(form.row(PURPOSE).unwrap().label, "Appearance");
        assert_eq!(form.next_page(), Some(1));
    }

    #[test]
    fn a_new_source_of_suggestions_is_no_new_form() {
        let fields = |make: fn() -> Option<Secret>| NewPassword {
            suggestion: Suggestion::new(make),
            ..NewPassword::default()
        };
        let some = fields(|| Some(Secret::new("six words".into())));
        assert_eq!(some, fields(|| None));
        assert_eq!(some.suggestion.make().unwrap().text(), "six words");
    }
}
