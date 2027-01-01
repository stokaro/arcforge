//! Select by Filter (#47): the rules of a filter, and under them the exact
//! entries they take from the open archive.
//!
//! The list is found again after every change of the rules or of the
//! document, and after a pause when the user types a value. Until it is
//! there, and while a rule has no usable value, the buttons that act on it
//! are off. The search field of the archive window plays no part here, and
//! nothing here changes a saved filter except Save as and Save Changes.

use std::sync::Arc;

use arcforge_core::archive::{FilterProgram, FilterRules};
use arcforge_core::settings::saved::{SavedError, SavedList};
use arcforge_form::{Control, Form, FormEvent, Page, Row, Table, TableRow};

use super::FormWindow;
use super::settings::{choice, column, row, table_button};
use crate::ArchiveWorkspace;
use crate::display::format_bytes;
use crate::filter_preview::{Finding, Job, Line, Preview};
use crate::filter_rules::{
    Condition, EXCLUDE, Editor, Group, INCLUDE, Item, Leaf, Problem, kind_label, kinds,
};
use crate::filter_selection::{FilterAction, many, taken_text};
use crate::jobs::PreparedDocument;
use crate::new_archive::platform_case;
use crate::open_failure::group_digits;
use crate::preferences::{Change, FilterChange};

mod key {
    pub const FILTER: u16 = 1;
    pub const SAVE_AS: u16 = 2;
    pub const RULES: u16 = 4;
    pub const GROUP: u16 = 5;
    pub const CONDITION: u16 = 6;
    pub const VALUE: u16 = 7;
    pub const KIND: u16 = 8;
    pub const MATCH_CASE: u16 = 9;
    pub const AFFECTED: u16 = 10;
}

mod button {
    pub const ADD_RULE: u16 = 1;
    pub const ADD_GROUP: u16 = 2;
    pub const REMOVE: u16 = 3;
    pub const SELECT: u16 = 4;
    pub const EXTRACT: u16 = 5;
    pub const DELETE: u16 = 6;
    pub const START_OVER: u16 = 7;
    pub const SAVE_CHANGES: u16 = 8;
}

/// Lines of the list of affected entries that are shown at once. A long
/// list is split, so every entry can be seen and the window stays quick.
const PART: usize = 1000;
/// Most parts the window offers; their size grows from there.
const PARTS: usize = 500;
/// How long the list waits for the next letter of a value, in seconds. A run
/// over a large archive starts once the user stops typing, not at each letter.
const PAUSE: f64 = 0.25;

/// The rules the window opens with.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FilterStart {
    /// Those it had when it closed.
    Last,
    New,
    /// A saved filter, by its ID.
    Saved(String),
}

/// The rules, and the saved filter they came from.
#[derive(Clone, Debug)]
pub(super) struct Rules {
    editor: Editor,
    saved: Option<String>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            editor: Editor::new(),
            saved: None,
        }
    }
}

pub(super) struct State {
    rules: Rules,
    /// The selected line of the rules.
    selected: Option<u32>,
    /// The name the rules could not be saved under, and why.
    refused: Option<(String, SavedError)>,
    /// The document the list is for, and how many of its states this window
    /// has seen. Every staged change, other reading of the names and reload
    /// is a new one.
    document: Option<Arc<PreparedDocument>>,
    generation: u64,
    job: Option<Job>,
    /// The last answer. It stays on screen while the next one is found.
    finding: Option<Finding>,
    /// Whether `finding` is for these rules and this state.
    current: bool,
    /// When the next run may start, on egui's clock.
    due: Option<f64>,
    /// An edit can arrive outside a frame. Arm its delay at the next
    /// update without postponing the scan on subsequent repaints.
    #[cfg(target_os = "macos")]
    pause_pending: bool,
    part: usize,
    /// The selected line of the list.
    line: Option<u32>,
}

impl State {
    fn new(rules: Rules) -> Self {
        Self {
            selected: rules.editor.nodes().get(1).map(|node| node.key),
            rules,
            refused: None,
            document: None,
            generation: 0,
            job: None,
            finding: None,
            current: false,
            due: None,
            #[cfg(target_os = "macos")]
            pause_pending: false,
            part: 0,
            line: None,
        }
    }

    pub(super) fn into_rules(self) -> Rules {
        self.rules
    }

    fn rules_changed(&mut self) {
        self.current = false;
        self.due = None;
        #[cfg(target_os = "macos")]
        {
            self.pause_pending = true;
        }
        self.job = None;
        self.refused = None;
    }

    /// Note which document is open. The list of another state is out of
    /// date from here on, also for a button pressed before the next frame.
    fn follow(&mut self, document: Option<&Arc<PreparedDocument>>) {
        let same = match (&self.document, document) {
            (Some(known), Some(open)) => Arc::ptr_eq(known, open),
            (None, None) => true,
            _ => false,
        };
        if !same {
            #[cfg(target_os = "macos")]
            if self.document.is_some() {
                self.pause_pending = document.is_some();
                self.due = None;
            }
            self.document = document.cloned();
            self.generation += 1;
            self.current = false;
            self.job = None;
            if document.is_none() {
                self.finding = None;
            }
        }
    }

    /// Take an answer that came, and start the next run if one is due.
    fn update(&mut self, context: &egui::Context) {
        if let Some(finding) = self.job.as_ref().and_then(Job::poll) {
            self.take(finding);
        }
        if !self.current && self.job.is_none() {
            let now = context.input(|input| input.time);
            #[cfg(target_os = "macos")]
            if std::mem::take(&mut self.pause_pending) {
                self.due.get_or_insert(now + PAUSE);
            }
            let left = self.due.map_or(0.0, |due| due - now);
            if left > 0.0 {
                context.request_repaint_after_secs(left as f32);
                return;
            }
            let document = self
                .document
                .clone()
                .map(|document| (document, self.generation));
            self.job = Some(Job::start(&self.rules.editor, document, context));
        }
    }

    fn take(&mut self, finding: Finding) {
        self.job = None;
        self.finding = Some(finding);
        self.current = true;
        self.part = 0;
        self.line = None;
    }

    /// What the filter takes from the document as it is now.
    fn preview(&self) -> Option<&Preview> {
        match &self.finding {
            Some(Finding::Preview(preview)) if self.current => Some(preview),
            _ => None,
        }
    }

    fn problem(&self) -> Option<&Problem> {
        match &self.finding {
            Some(Finding::Problem(problem)) if self.current => Some(problem),
            _ => None,
        }
    }

    fn add(&mut self, pressed: u16) {
        let editor = &mut self.rules.editor;
        let added = if pressed == button::ADD_GROUP {
            editor.add_group(self.selected)
        } else {
            editor.add_rule(self.selected)
        };
        self.selected = Some(added);
        self.rules_changed();
    }

    /// The parts of the list: its taken lines, then the undecided ones.
    fn parts(&self) -> (usize, usize, usize) {
        let (taken, undecided) = match &self.finding {
            Some(Finding::Preview(preview)) => (preview.len(), preview.undecided()),
            _ => (0, 0),
        };
        let size = PART.max(taken.max(undecided).div_ceil(PARTS));
        (size, taken.div_ceil(size).max(1), undecided.div_ceil(size))
    }

    fn part_titles(&self) -> Vec<String> {
        let Some(Finding::Preview(preview)) = &self.finding else {
            return Vec::new();
        };
        let (size, taken, undecided) = self.parts();
        if taken == 1 && undecided == 0 {
            return Vec::new();
        }
        let title = |name: &str, part: usize, parts: usize, count: usize| {
            if parts == 1 {
                return format!("{name} ({})", group_digits(count as u64));
            }
            let first = part * size;
            format!(
                "{name} {}–{}",
                group_digits(first as u64 + 1),
                group_digits(count.min(first + size) as u64)
            )
        };
        (0..taken)
            .map(|part| title("Affected", part, taken, preview.len()))
            .chain(
                (0..undecided).map(|part| title("Undecided", part, undecided, preview.undecided())),
            )
            .collect()
    }

    fn lines(&self) -> Vec<TableRow> {
        let Some(Finding::Preview(preview)) = &self.finding else {
            return Vec::new();
        };
        let (size, taken, _) = self.parts();
        let line = |line: Line, at: usize| TableRow {
            key: u32::try_from(at).unwrap_or(u32::MAX),
            cells: vec![
                arcforge_core::archive::escape_display(&line.path),
                line.kind,
                line.size.map(format_bytes).unwrap_or_default(),
                arcforge_core::archive::escape_display(&line.reason),
            ],
            enabled: true,
            ..TableRow::default()
        };
        match self.part.checked_sub(taken) {
            None => (self.part * size..(self.part + 1) * size)
                .map_while(|at| Some(line(preview.line(at)?, at)))
                .collect(),
            Some(part) => (part * size..(part + 1) * size)
                .map_while(|at| Some(line(preview.undecided_line(at)?, at)))
                .collect(),
        }
    }

    /// The title of the list, which says how much the filter takes.
    fn title(&self) -> String {
        if !self.current && self.document.is_some() {
            return "Affected entries: finding them…".into();
        }
        let Some(preview) = self.preview() else {
            return "Affected entries".into();
        };
        let counts = preview.counts();
        if preview.is_empty() {
            return "Affected entries: none".into();
        }
        let size = if counts.files == counts.unknown_sizes {
            String::new()
        } else {
            format!(", {}", format_bytes(counts.bytes))
        };
        format!("Affected entries: {}{size}", taken_text(&counts))
    }

    /// What the numbers do not say. They stay with the old list while the
    /// next one is found.
    fn notes(&self) -> String {
        let Some(Finding::Preview(preview)) = &self.finding else {
            return String::new();
        };
        let counts = preview.counts();
        let mut notes = Vec::new();
        if counts.files_through_folders > 0 {
            notes.push(format!(
                "{} through a matching folder.",
                if counts.files_through_folders == 1 {
                    "1 of the files is taken".into()
                } else {
                    format!(
                        "{} of the files are taken",
                        group_digits(counts.files_through_folders as u64)
                    )
                }
            ));
        }
        if counts.unknown_sizes > 0 {
            notes.push(format!(
                "{} no recorded size.",
                many(counts.unknown_sizes, "file has", "files have")
            ));
        }
        if counts.partial_folders > 0 {
            notes.push(format!(
                "{} because something in {} stays.",
                many(counts.partial_folders, "folder stays", "folders stay"),
                if counts.partial_folders == 1 {
                    "it"
                } else {
                    "them"
                }
            ));
        }
        if counts.undecided > 0 {
            notes.push(format!(
                "{} out, as the archive does not say what a rule asks for.",
                many(counts.undecided, "entry is left", "entries are left")
            ));
        }
        notes.join(" ")
    }

    /// What an empty list says.
    fn empty(&self) -> String {
        match &self.finding {
            _ if !self.current && self.document.is_some() => String::new(),
            Some(Finding::Problem(problem)) => {
                format!("The filter cannot be used yet: {}.", problem.reason)
            }
            Some(Finding::Failed(reason)) => reason.clone(),
            _ if self.document.is_none() => "Open an archive to see what this filter takes.".into(),
            _ => "Nothing in this archive matches.".into(),
        }
    }
}

/// `text` with a capital letter and a period.
fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters
        .next()
        .map(|letter| letter.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), letters.as_str())
}

impl ArchiveWorkspace {
    /// Open the window, or bring it to the front, with the rules `start`.
    pub(crate) fn open_filter(&mut self, start: FilterStart) {
        let next = match start {
            FilterStart::Last if self.forms.filter.is_some() => None,
            FilterStart::Last => Some(self.forms.last_filter.take().unwrap_or_default()),
            FilterStart::New => Some(Rules::default()),
            FilterStart::Saved(id) => self.saved_rules(&id),
        };
        if self.forms.filter.is_some() {
            self.forms.activate[FormWindow::Filter as usize] = true;
        }
        if let Some(next) = next {
            let left = self.forms.filter.take().map(State::into_rules);
            if let Some(left) = left.or(self.forms.last_filter.take())
                && self.unsaved(&left)
            {
                self.forms.unsaved_filters.push(left);
            }
            // What was changed and not saved comes back with its filter.
            let filter = self.saved_filter_of(&next);
            let kept = (self.forms.unsaved_filters.iter())
                .rposition(|rules| self.saved_filter_of(rules) == filter);
            let rules = kept.map_or(next, |at| self.forms.unsaved_filters.remove(at));
            self.forms.filter = Some(State::new(rules));
        }
    }

    /// The saved filter `rules` came from, unless it was removed since.
    fn saved_filter_of<'a>(&self, rules: &'a Rules) -> Option<&'a str> {
        rules
            .saved
            .as_deref()
            .filter(|id| self.saved_filters.get(id).is_some())
    }

    /// The rules to start again with: those of the saved filter, or none.
    fn first_rules(&self, rules: &Rules) -> Rules {
        self.saved_filter_of(rules)
            .and_then(|id| self.saved_rules(id))
            .unwrap_or_default()
    }

    fn unsaved(&self, rules: &Rules) -> bool {
        !rules.editor.same_rules(&self.first_rules(rules).editor)
    }

    /// Whether the saved filter of the window could take its rules.
    fn can_save_changes(&self, state: &State) -> bool {
        let saved = state.rules.saved.as_deref();
        let saved = saved.and_then(|id| self.saved_rules(id));
        state.problem().is_none()
            && saved.is_some_and(|saved| !state.rules.editor.same_rules(&saved.editor))
    }

    /// A saved filter goes, and with it what was changed in it.
    pub(super) fn forget_unsaved_filter(&mut self, id: &str) {
        self.forms
            .unsaved_filters
            .retain(|rules| rules.saved.as_deref() != Some(id));
    }

    fn saved_rules(&self, id: &str) -> Option<Rules> {
        let saved = self.saved_filters.get(id)?;
        Some(Rules {
            editor: Editor::of(saved.value.as_ref().ok()?),
            saved: Some(saved.id.clone()),
        })
    }

    /// The saved filters this version can use.
    fn usable_filters(&self) -> Vec<(String, String)> {
        self.saved_filters
            .items()
            .iter()
            .filter(|item| item.value.is_ok())
            .map(|item| (item.id.clone(), item.name.clone()))
            .collect()
    }

    pub(super) fn filter_form(&mut self, context: &egui::Context) -> Option<Form> {
        // Taken for the frame: the rows read the state and the workspace.
        let mut state = self.forms.filter.take()?;
        state.follow(self.document.as_ref());
        state.update(context);
        let mut rows = self.filter_rows(&state);
        let can_save = self.can_save_changes(&state);
        rows.push(rules_row(&state, self.unsaved(&state.rules), can_save));
        rows.extend(selected_rows(&state));
        rows.push(self.affected_row(&state));
        self.forms.filter = Some(state);
        let title = platform_case("Select by Filter");
        Some(Form {
            title: title.clone(),
            pages: vec![Page {
                title,
                symbol: "line.3.horizontal.decrease.circle",
                rows,
                ..Page::default()
            }],
            ..Form::default()
        })
    }

    fn filter_rows(&self, state: &State) -> Vec<Row> {
        let saved = self.usable_filters();
        let from = state
            .rules
            .saved
            .as_ref()
            .and_then(|id| saved.iter().position(|(saved, _)| saved == id));
        let mut rows = vec![row(
            key::FILTER,
            "Filter",
            "",
            Control::Choice {
                options: std::iter::once(platform_case("New Filter"))
                    .chain(saved.iter().map(|(_, name)| name.clone()))
                    .collect(),
                selected: from.map_or(0, |at| at + 1),
            },
        )];
        rows.push(Row {
            enabled: state.problem().is_none(),
            ..row(
                key::SAVE_AS,
                "Save as",
                state
                    .refused
                    .as_ref()
                    .map(|(_, error)| error.to_string())
                    .unwrap_or_default(),
                Control::Text {
                    value: state
                        .refused
                        .as_ref()
                        .map(|(name, _)| name.clone())
                        .unwrap_or_default(),
                    hint: "Name for a new saved filter".into(),
                    live: false,
                },
            )
        });
        rows
    }

    fn affected_row(&self, state: &State) -> Row {
        let preview = state.preview().filter(|preview| !preview.is_empty());
        let ready = preview.is_some() && self.can_use_filter();
        let supports = |operation| ready && self.supports(operation);
        use arcforge_core::archive::ArchiveCapability;
        let in_archive = preview.is_some_and(|preview| preview.archive_entries() > 0);
        let rows = state.lines();
        let selected = state
            .line
            .and_then(|key| rows.iter().position(|row| row.key == key));
        row(
            key::AFFECTED,
            &state.title(),
            state.notes(),
            Control::Table(Table {
                columns: vec![
                    column("Path", 50),
                    column("Kind", 16),
                    column("Size", 12),
                    column("Why", 22),
                ],
                rows,
                selected,
                filters: state.part_titles(),
                filter: state.part,
                buttons: vec![
                    table_button(button::SELECT, "Select", ready),
                    table_button(
                        button::EXTRACT,
                        "Extract…",
                        in_archive && supports(ArchiveCapability::Extract),
                    ),
                    table_button(
                        button::DELETE,
                        "Delete",
                        supports(ArchiveCapability::Delete),
                    ),
                ],
                empty: state.empty(),
                ..Table::default()
            }),
        )
    }

    pub(super) fn apply_filter_event(&mut self, event: FormEvent, context: &egui::Context) {
        let document = self.document.clone();
        let Some(state) = &mut self.forms.filter else {
            return;
        };
        state.follow(document.as_ref());
        match event {
            FormEvent::Choose {
                row: key::FILTER,
                option,
            } => {
                let chosen = option
                    .checked_sub(1)
                    .map(|at| self.usable_filters().get(at).map(|(id, _)| id.clone()));
                match chosen {
                    None => self.open_filter(FilterStart::New),
                    Some(Some(id)) => self.open_filter(FilterStart::Saved(id)),
                    Some(None) => {}
                }
            }
            FormEvent::Choose { row, option } => state.choose(row, option),
            FormEvent::Toggle {
                row: key::MATCH_CASE,
                on,
            } => state.change(|leaf| leaf.match_case = on),
            FormEvent::Edit {
                row: key::VALUE,
                text,
            } => {
                state.change(|leaf| leaf.text = text);
                state.due = Some(context.input(|input| input.time) + PAUSE);
            }
            FormEvent::Edit {
                row: key::SAVE_AS,
                text,
            } => self.save_filter_as(&text, context),
            FormEvent::Select { row, item } => state.select(row, item),
            FormEvent::Filter {
                row: key::AFFECTED,
                filter,
            } => {
                let (_, taken, undecided) = state.parts();
                if filter < taken + undecided {
                    state.part = filter;
                    state.line = None;
                }
            }
            FormEvent::TableButton { row, button, item } => {
                state.select(row, item);
                self.press_filter_button(button, context);
            }
            _ => {}
        }
    }

    fn press_filter_button(&mut self, pressed: u16, context: &egui::Context) {
        let Some(state) = &mut self.forms.filter else {
            return;
        };
        let action = match pressed {
            button::ADD_RULE | button::ADD_GROUP => return state.add(pressed),
            button::REMOVE => {
                if let Some(key) = state.selected
                    && let Some(next) = state.rules.editor.remove(key)
                {
                    state.selected = Some(next);
                    state.rules_changed();
                }
                return;
            }
            button::START_OVER => {
                if let Some(state) = self.forms.filter.take() {
                    self.forms.filter = Some(State::new(self.first_rules(&state.rules)));
                }
                return;
            }
            button::SAVE_CHANGES => return self.save_filter_changes(context),
            button::SELECT => FilterAction::Select,
            button::EXTRACT => FilterAction::Extract,
            button::DELETE => FilterAction::Delete,
            _ => return,
        };
        // Taken for a moment: where this window holds the archive window, the
        // archive waits for it.
        let Some(mut state) = self.forms.filter.take() else {
            return;
        };
        // A text that ended with this click has changed the rules: the user
        // has not seen the new list, so nothing acts on it yet.
        let enabled = match &self.affected_row(&state).control {
            Control::Table(table) => table
                .buttons
                .iter()
                .any(|button| button.key == pressed && button.enabled),
            _ => false,
        };
        let generation = state.generation;
        let finding = if enabled { state.finding.take() } else { None };
        self.forms.filter = Some(state);
        let Some(Finding::Preview(preview)) = finding else {
            return;
        };
        self.forms.close(FormWindow::Filter);
        self.apply_filter(action, preview, generation, context);
    }

    /// The rules of the window, if they can be saved.
    fn rules_to_save(&self) -> Option<FilterRules> {
        let rules = self.forms.filter.as_ref()?.rules.editor.rules().ok()?;
        // What cannot be read back must not be saved.
        FilterProgram::compile(&rules).ok()?;
        Some(rules)
    }

    fn save_filter_as(&mut self, name: &str, context: &egui::Context) {
        if name.trim().is_empty() {
            return;
        }
        let Some(rules) = self.rules_to_save() else {
            return;
        };
        let mut list = self.saved_filters.clone();
        let saved = list.add(name, rules);
        if let Ok(id) = &saved {
            self.keep_filter(list, id, context);
        }
        if let Some(state) = &mut self.forms.filter {
            match saved {
                Ok(id) => {
                    state.rules.saved = Some(id);
                    state.refused = None;
                }
                Err(error) => state.refused = Some((name.to_owned(), error)),
            }
        }
    }

    fn save_filter_changes(&mut self, context: &egui::Context) {
        let saved = self
            .forms
            .filter
            .as_ref()
            .and_then(|state| state.rules.saved.clone());
        if let Some(id) = saved
            && let Some(rules) = self.rules_to_save()
        {
            let mut list = self.saved_filters.clone();
            if list.replace(&id, rules).is_ok() {
                self.keep_filter(list, &id, context);
            }
        }
    }

    /// Take `list`, where the filter `id` is new or changed, as the saved
    /// filters and write that filter to the settings.
    pub(super) fn keep_filter(
        &mut self,
        list: SavedList<FilterRules>,
        id: &str,
        context: &egui::Context,
    ) {
        let change = FilterChange::put(&list, id);
        self.saved_filters = list;
        if let Some(change) = change {
            self.save_setting(Change::Filter(change), context);
        }
    }
}

impl State {
    fn change(&mut self, change: impl FnOnce(&mut Leaf)) {
        if let Some(leaf) = self
            .selected
            .and_then(|key| self.rules.editor.leaf_mut(key))
        {
            change(leaf);
            self.rules_changed();
        }
    }

    fn choose(&mut self, row: u16, option: usize) {
        let Some(selected) = self.selected else {
            return;
        };
        let editor = &mut self.rules.editor;
        match row {
            key::GROUP => {
                if let Some(chosen) = Group::ALL.get(option)
                    && let Some(group) = editor.group_mut(selected)
                {
                    *group = *chosen;
                }
            }
            key::CONDITION => {
                if let Some(Item::Leaf(leaf)) = editor.node(selected).map(|node| &node.item)
                    && let Some(condition) = conditions(leaf).get(option).copied()
                {
                    editor.set_condition(selected, condition);
                }
            }
            key::KIND => {
                if let Some(kind) = kinds().get(option).copied() {
                    self.change(|leaf| leaf.kind = kind);
                }
            }
            _ => return,
        }
        self.rules_changed();
    }

    fn select(&mut self, row: u16, item: Option<u32>) {
        match row {
            key::RULES => {
                self.selected = item.filter(|key| self.rules.editor.node(*key).is_some());
            }
            key::AFFECTED => self.line = item,
            _ => {}
        }
    }
}

/// The conditions to choose from for a rule.
fn conditions(leaf: &Leaf) -> Vec<Condition> {
    let mut conditions = Condition::all();
    if leaf.condition == Condition::Everything {
        conditions.push(Condition::Everything);
    }
    conditions
}

fn rules_row(state: &State, unsaved: bool, can_save: bool) -> Row {
    const INDENT: &str = "    ";
    let editor = &state.rules.editor;
    let wrong = state.problem().and_then(|problem| problem.key);
    let rows: Vec<TableRow> = editor
        .nodes()
        .iter()
        .enumerate()
        .map(|(at, node)| TableRow {
            key: node.key,
            cells: vec![format!(
                "{}{}{}",
                INDENT.repeat(node.depth),
                editor.line(at),
                if wrong == Some(node.key) {
                    " (incomplete)"
                } else {
                    ""
                }
            )],
            enabled: true,
            ..TableRow::default()
        })
        .collect();
    let selected = state
        .selected
        .and_then(|key| rows.iter().position(|row| row.key == key));
    row(
        key::RULES,
        "Rules",
        "A folder that matches brings everything in it. Select a rule to change it.",
        Control::Table(Table {
            columns: vec![column("", 100)],
            rows,
            selected,
            buttons: vec![
                table_button(button::ADD_RULE, "Add Rule", true),
                table_button(button::ADD_GROUP, "Add Group", true),
                table_button(button::REMOVE, "Remove", editor.can_remove(state.selected)),
                // Back to the saved rules, or to an empty filter.
                table_button(button::START_OVER, "Start Over", unsaved),
                table_button(button::SAVE_CHANGES, "Save Changes", can_save),
            ],
            short: true,
            ..Table::default()
        }),
    )
}

/// The controls for the selected line of the rules.
fn selected_rows(state: &State) -> Vec<Row> {
    let Some(node) = state.selected.and_then(|key| state.rules.editor.node(key)) else {
        return Vec::new();
    };
    let leaf = match &node.item {
        Item::Group(group) => {
            let (label, detail) = match node.key {
                INCLUDE => (
                    "Take entries that match",
                    "Without a rule, every entry is taken.",
                ),
                EXCLUDE => (
                    "Leave out entries that match",
                    "These stay out even where a rule above takes them.",
                ),
                _ => ("The group matches with", ""),
            };
            return vec![row(
                key::GROUP,
                label,
                detail,
                choice(&Group::ALL, group, |group| {
                    match group {
                        Group::All => "All of its rules",
                        Group::Any => "Any of its rules",
                        Group::None => "None of its rules",
                    }
                    .into()
                }),
            )];
        }
        Item::Leaf(leaf) => leaf,
    };
    let problem = state
        .problem()
        .filter(|problem| problem.key == Some(node.key))
        .map(|problem| sentence(&problem.reason));
    let mut rows = vec![row(
        key::CONDITION,
        "Rule",
        "",
        choice(&conditions(leaf), &leaf.condition, |condition| {
            condition.label()
        }),
    )];
    let help = problem.unwrap_or_else(|| leaf.condition.help().to_owned());
    if leaf.condition == Condition::Kind {
        rows.push(row(
            key::KIND,
            "Kind",
            help,
            choice(&kinds(), &leaf.kind, |kind| kind_label(*kind).into()),
        ));
    } else if leaf.condition.takes_text() {
        rows.push(row(
            key::VALUE,
            "Value",
            help,
            Control::Text {
                value: leaf.text.clone(),
                hint: leaf.condition.hint().into(),
                live: true,
            },
        ));
    }
    if leaf.condition.has_case() {
        rows.push(row(
            key::MATCH_CASE,
            "Match case",
            "",
            Control::Toggle(leaf.match_case),
        ));
    }
    rows
}

/// Wait for the list, in a test that steps the workspace.
#[cfg(test)]
impl ArchiveWorkspace {
    /// Whether a run over the archive is on its way.
    pub(crate) fn filter_runs(&self) -> bool {
        self.forms
            .filter
            .as_ref()
            .is_some_and(|state| state.job.is_some())
    }

    pub(crate) fn finish_filter(&mut self, context: &egui::Context) {
        while self.filter_form(context).is_some() {
            let state = self.forms.filter.as_mut().expect("the window is open");
            if !state.current && state.due.take().is_some() && state.job.is_none() {
                continue;
            }
            let Some(job) = &state.job else {
                return;
            };
            let finding = job.wait();
            state.take(finding);
        }
    }
}
