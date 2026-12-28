//! The rows of the page Files: the chosen items, everything in them, and
//! what will not be packed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arcforge_core::archive::{
    ArchiveError, CancellationToken, InputAction, InputPlan, LeftOut, PlannedInput,
    ZipInputMetadata, ZipInputPermissions, ZipInputTime, escape_display,
};
use arcforge_form::{TableQuery, TableRow};

use super::CreationPlan;
use super::aside::{Question, check};
use crate::open_failure::group_digits;
use crate::{display, forms, native_path};

/// The form with these rows is made again in each frame, so a list has no
/// more than this. The number of all of them is over the list.
const SHOWN: usize = 1000;

/// What the plan says about the chosen items. Made once for each plan.
#[derive(Clone, Debug, Default)]
pub(crate) struct Contents {
    pub files: usize,
    pub folders: usize,
    /// Only the files that will be packed.
    pub bytes: u64,
    /// Left out although they exist and were asked for.
    pub problems: usize,
    /// Links whose target is a place on this computer or is missing, and the
    /// first of them with its target.
    outside: usize,
    first_outside: Option<[String; 2]>,
    chosen: HashMap<PathBuf, Chosen>,
    all: List,
    left_out: List,
}

#[derive(Clone, Debug, Default)]
struct List {
    rows: Vec<TableRow>,
    count: usize,
}

impl List {
    fn add(&mut self, row: impl FnOnce(u32) -> TableRow) {
        if self.rows.len() < SHOWN {
            let key = u32::try_from(self.count).unwrap_or(u32::MAX);
            self.rows.push(row(key));
        }
        self.count += 1;
    }
}

/// One chosen file or folder with everything in it.
#[derive(Clone, Debug, Default)]
struct Chosen {
    bytes: u64,
    /// Files and folders in it that will be packed.
    items: usize,
    kind: String,
    detail: String,
}

/// The views over the list of files.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum View {
    #[default]
    Chosen,
    All,
    LeftOut,
}

impl View {
    pub(super) const ALL: [Self; 3] = [Self::Chosen, Self::All, Self::LeftOut];

    /// Whether a file of the plan is in the view. The chosen items are not
    /// all in a plan.
    fn has(self, item: &PlannedInput) -> bool {
        match self {
            Self::Chosen => false,
            Self::All => item.action == InputAction::Add,
            Self::LeftOut => matches!(item.action, InputAction::Skip { .. }),
        }
    }

    fn row(self, item: &PlannedInput, key: u32, zip: bool) -> TableRow {
        let third = match &item.action {
            InputAction::Skip { reason } => sentence(&reason.to_string()),
            _ => kind(item),
        };
        TableRow {
            key,
            cells: vec![name(item), size(item), third],
            detail: detail(item, zip),
            enabled: true,
            ..TableRow::default()
        }
    }
}

impl Contents {
    /// For the worker: there can be very many files.
    pub(crate) fn of(
        plan: &CreationPlan,
        sources: &[PathBuf],
        zip: bool,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let mut contents = Self {
            chosen: sources
                .iter()
                .map(|source| (source.clone(), Chosen::default()))
                .collect(),
            ..Self::default()
        };
        let mut done = Ok(());
        plan.for_each(&mut |plan| {
            if done.is_ok() {
                done = contents.add_plan(plan, zip, cancel);
            }
        });
        done.map(|()| contents)
    }

    fn add_plan(
        &mut self,
        plan: &InputPlan,
        zip: bool,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        for item in &plan.items {
            check(cancel)?;
            if let Some(link) = item.link.as_ref().filter(|_| item.link_warning().is_some()) {
                self.outside += 1;
                self.first_outside
                    .get_or_insert_with(|| [item.path.clone(), link.target.clone()]);
            }
            let packed = item.action == InputAction::Add;
            if packed {
                if item.directory {
                    self.folders += 1;
                } else {
                    self.files += 1;
                    self.bytes += item.size;
                }
            }
            if let InputAction::Skip { reason } = &item.action {
                self.problems += usize::from(reason.is_problem());
            }
            if View::LeftOut.has(item) {
                self.left_out.add(|key| View::LeftOut.row(item, key, zip));
            }
            if View::All.has(item) {
                self.all.add(|key| View::All.row(item, key, zip));
            }
            let Some(source) = item.source.as_deref() else {
                continue;
            };
            let root = source
                .ancestors()
                .find(|folder| self.chosen.contains_key(*folder))
                .map(Path::to_path_buf);
            if let Some(chosen) =
                root.and_then(|root| self.chosen.get_mut(&root).map(|it| (root, it)))
            {
                let (root, chosen) = chosen;
                if root == source {
                    chosen.kind = kind(item);
                    chosen.detail = detail(item, zip);
                } else if packed {
                    chosen.items += 1;
                }
                if packed && !item.directory {
                    chosen.bytes += item.size;
                }
            }
        }
        Ok(())
    }

    /// What to know about links that lead out of the archive. The text of
    /// each one under the list has the rest.
    pub(super) fn link_note(&self) -> Option<String> {
        let names = self.first_outside.as_ref()?;
        let [path, target] = names
            .each_ref()
            .map(|text| format!("“{}”", crate::bounded_display(text)));
        Some(match self.outside {
            1 => format!(
                "{path} is a link to {target}. On another computer it can lead somewhere else or nowhere."
            ),
            count => format!(
                "{}, such as {path} to {target}, can lead somewhere else or nowhere on another computer.",
                counted(count as u64, "link", "links")
            ),
        })
    }

    pub(super) fn count(&self, view: View) -> usize {
        match view {
            View::Chosen => self.chosen.len(),
            View::All => self.all.count,
            View::LeftOut => self.left_out.count,
        }
    }

    /// "12 files, 48 MB".
    pub(super) fn summary(&self) -> String {
        let size = display::format_bytes(self.bytes);
        match (self.files, self.folders) {
            (0, 0) => "Nothing to pack".into(),
            (0, folders) => counted(folders as u64, "folder", "folders"),
            (files, _) => format!("{}, {size}", counted(files as u64, "file", "files")),
        }
    }

    /// The first rows of a view. Before the first plan the chosen items have
    /// only their names.
    pub(super) fn rows(&self, view: View, sources: &[PathBuf]) -> Vec<TableRow> {
        match view {
            View::All => self.all.rows.clone(),
            View::LeftOut => self.left_out.rows.clone(),
            View::Chosen => {
                let sources = sources.iter().take(SHOWN);
                sources.map(|source| self.chosen_row(source)).collect()
            }
        }
    }

    fn chosen_row(&self, source: &Path) -> TableRow {
        let chosen = self.chosen.get(source);
        let known = chosen.filter(|chosen| !chosen.kind.is_empty());
        let kind = known.map_or_else(String::new, |chosen| match chosen.items {
            0 => chosen.kind.clone(),
            items => format!(
                "{}, {}",
                chosen.kind,
                counted(items as u64, "item", "items")
            ),
        });
        TableRow {
            key: key(source),
            cells: vec![
                source.file_name().map_or_else(
                    || native_path::bounded(source),
                    |name| native_path::bounded(Path::new(name)),
                ),
                known.map_or_else(String::new, |chosen| display::format_bytes(chosen.bytes)),
                kind,
            ],
            detail: known.map_or_else(
                || native_path::display(source),
                |chosen| chosen.detail.clone(),
            ),
            enabled: true,
            ..TableRow::default()
        }
    }

    /// The page has only the first rows of a view, so it needs a search.
    pub(super) fn is_long(&self, view: View) -> bool {
        self.count(view) > SHOWN
    }

    /// Why the list is shorter than its number, or nothing.
    pub(super) fn shortened(&self, view: View) -> Option<String> {
        self.is_long(view).then(|| {
            let shown = shown_of(self.count(view));
            format!("{shown} The search finds the others.")
        })
    }
}

fn shown_of(count: usize) -> String {
    let [shown, count] = [SHOWN, count].map(|number| group_digits(number as u64));
    format!("The list shows the first {shown} of {count}.")
}

/// What the search over a long list finds, in all of its rows.
pub(super) struct ListSearch {
    pub contents: Arc<Contents>,
    pub plan: Option<CreationPlan>,
    pub sources: Arc<Vec<PathBuf>>,
    pub view: View,
    pub query: String,
    pub zip: bool,
}

impl ListSearch {
    /// Whether this looks for `query` in the list that is on screen.
    pub(super) fn is_for(&self, contents: &Arc<Contents>, view: View, query: &str) -> bool {
        Arc::ptr_eq(&self.contents, contents) && self.view == view && self.query == query
    }
}

impl Question for ListSearch {
    type Answer = Found;
    const THREAD: &'static str = "arcforge-list-search";

    fn answer(&self, cancel: &CancellationToken) -> Found {
        let query = TableQuery::new(&self.query);
        let mut found = Found::default();
        let mut add = |row: TableRow| {
            if query.finds(&row) {
                found.count += 1;
                if found.rows.len() < SHOWN {
                    found.rows.push(row);
                }
            }
        };
        if self.view == View::Chosen {
            for source in self.sources.iter() {
                if cancel.is_cancelled() {
                    break;
                }
                add(self.contents.chosen_row(source));
            }
        } else if let Some(plan) = &self.plan {
            let mut key = 0;
            plan.for_each(&mut |plan| {
                for item in plan.items.iter().filter(|item| self.view.has(item)) {
                    if cancel.is_cancelled() {
                        break;
                    }
                    add(self.view.row(item, key, self.zip));
                    key = key.saturating_add(1);
                }
            });
        }
        found
    }
}

/// The rows that a search found, no more than a list has.
#[derive(Clone, Debug, Default)]
pub(super) struct Found {
    pub rows: Vec<TableRow>,
    count: usize,
}

impl Found {
    pub(super) fn shortened(&self) -> Option<String> {
        (self.count > SHOWN).then(|| shown_of(self.count))
    }
}

/// A changed file was still included. Keep this warning separate from
/// omissions, even if a single creation had both kinds of problems.
pub(super) fn changed_text<'a>(mut changed: impl Iterator<Item = &'a str>) -> Option<String> {
    let first = crate::bounded_display(changed.next()?);
    let more = changed.count();
    let what = if more == 0 {
        format!("“{first}”")
    } else {
        format!(
            "“{first}” and {}",
            counted(more as u64, "more item", "more items")
        )
    };
    Some(format!(
        "{what} changed during creation. Check the archived contents before removing the originals."
    ))
}

/// What was asked for and is not in the archive, for the report. Links that
/// the format does not hold, pipes and sockets are only in Activity, with all
/// the others: the window says before that they stay out.
pub(super) fn left_out_text<'a>(left_out: impl Iterator<Item = &'a LeftOut>) -> Option<String> {
    let mut problems = left_out.filter(|item| item.reason.is_problem());
    let first = problems.next()?;
    let count = 1 + problems.count() as u64;
    let name = crate::bounded_display(&first.path);
    let reason = &first.reason;
    Some(sentence(&if count == 1 {
        format!("“{name}” is not in the archive: it {reason}")
    } else {
        let more = counted(count - 1, "more item", "more items");
        format!("“{name}” and {more} are not in the archive. The first {reason}")
    }))
}

/// Names a chosen item, whatever its position.
pub(super) fn key(source: &Path) -> u32 {
    forms::table_key(source.as_os_str().as_encoded_bytes().iter().copied())
}

fn name(item: &PlannedInput) -> String {
    if item.path.is_empty() {
        item.source
            .as_deref()
            .map_or_else(String::new, native_path::bounded)
    } else {
        crate::bounded_display(&item.path)
    }
}

fn size(item: &PlannedInput) -> String {
    if item.directory {
        String::new()
    } else {
        display::format_bytes(item.size)
    }
}

fn kind(item: &PlannedInput) -> String {
    if item.link.is_some() {
        return "Link".into();
    }
    if item.directory {
        return "Folder".into();
    }
    let suffix = Path::new(&item.path)
        .extension()
        .and_then(|suffix| suffix.to_str())
        .filter(|suffix| {
            suffix.len() <= 8
                && suffix
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric())
        });
    suffix.map_or_else(
        || "File".into(),
        |suffix| format!("{} file", suffix.to_ascii_uppercase()),
    )
}

/// The full text of a row: where the file is, its time and permissions, and
/// what the user should know about a link.
fn detail(item: &PlannedInput, zip: bool) -> String {
    let mut lines = Vec::new();
    if let Some(source) = &item.source {
        lines.push(native_path::display(source));
    }
    if let InputAction::Skip { reason } = &item.action {
        lines.push(sentence(&reason.to_string()));
    }
    if let Some(link) = &item.link {
        lines.push(format!("Link to {}", escape_display(&link.target)));
    }
    if let Some(warning) = item.link_warning() {
        lines.push(escape_display(&warning).to_string());
    }
    if let Some(metadata) = item.metadata() {
        let permissions = zip.then(|| permissions(&metadata)).flatten();
        let words: Vec<_> = [Some(changed(metadata.modification_time)), permissions]
            .into_iter()
            .flatten()
            .collect();
        lines.push(words.join(" · "));
    }
    lines.join("\n")
}

/// "Changed 2026-12-26 15:53:59 UTC".
fn changed(time: ZipInputTime) -> String {
    match time {
        ZipInputTime::Utc { .. } => {
            let text = time.to_string();
            let text = text.trim_start_matches("Modification time ");
            format!("Changed {}", text.trim_end_matches(" only"))
        }
        ZipInputTime::UnsupportedRange => {
            "Changed at a time that a ZIP cannot hold, so it gets the nearest one".into()
        }
        ZipInputTime::Unknown => "The time of its last change is not known".into(),
    }
}

/// The permissions that the archive gets, and those on the disk if a ZIP
/// cannot hold them.
fn permissions(metadata: &ZipInputMetadata) -> Option<String> {
    let kept = metadata.disk_mode;
    match metadata.permissions {
        ZipInputPermissions::PosixMode { mode } if mode == kept => {
            Some(format!("Permissions {mode:04o}"))
        }
        ZipInputPermissions::PosixMode { mode } => Some(format!(
            "Permissions {kept:04o} in the archive, {mode:04o} on the disk"
        )),
        ZipInputPermissions::ReadOnlyAttribute { read_only } => {
            read_only.then(|| "Read-only".into())
        }
    }
}

/// "3,000 files".
pub(super) fn counted(count: u64, singular: &str, plural: &str) -> String {
    let word = if count == 1 { singular } else { plural };
    format!("{} {word}", group_digits(count))
}

/// A reason of the core as a sentence of its own: "Does not exist."
pub(super) fn sentence(reason: &str) -> String {
    crate::sentences(&[reason.to_owned()])
}
