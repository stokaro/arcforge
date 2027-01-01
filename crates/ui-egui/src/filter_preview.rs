//! What a filter takes from the open archive (#47). The rules are compiled
//! and run on a thread of their own, so a slow pattern or a long list never
//! holds the window, and every change of the rules or of the document stops
//! the run before it.
//!
//! A [`Preview`] belongs to one state of one document. The workspace counts
//! those states, and the selection refuses to act on any other.

use std::collections::BTreeSet;
use std::sync::{Arc, mpsc};

use arcforge_core::archive::{
    ArchiveEntry, ArchiveError, ArchiveItem, CancellationToken, EntryId, FilterClock, FilterCounts,
    FilterError, FilterProgram, FilterRule, FilterRules, FilterScope, FilterSelection,
    MissingValue, filter_archive,
};

use super::filter_rules::{Editor, Problem};
use super::jobs::{PreparedDocument, ViewRow, check_cancel};
use super::{RowKey, native_path, row_key};

/// The answer of one run.
pub(super) enum Finding {
    /// The rules can be used, and no archive is open to use them on.
    Valid,
    Preview(Box<Preview>),
    Problem(Problem),
    /// Nothing is wrong with the rules, and yet there is no result.
    Failed(String),
}

/// A run that has not answered. Dropping it stops the run.
pub(super) struct Job {
    cancel: CancellationToken,
    answer: mpsc::Receiver<Finding>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Job {
    /// Find what the rules of `editor` take from the document, which is in
    /// its state number `generation`.
    pub(super) fn start(
        editor: &Editor,
        document: Option<(Arc<PreparedDocument>, u64)>,
        context: &egui::Context,
    ) -> Self {
        let cancel = CancellationToken::new();
        let (reply, answer) = mpsc::channel();
        let rules = editor.rules();
        let leaves = editor.leaves();
        let stop = cancel.clone();
        let repaint = context.clone();
        let failed = reply.clone();
        let spawned = std::thread::Builder::new()
            .name("arcforge-filter".into())
            .spawn(move || {
                let finding = find(rules, leaves, document, &stop);
                // Nobody waits for the answer of a stopped run.
                if !stop.is_cancelled() && reply.send(finding).is_ok() {
                    repaint.request_repaint();
                }
            });
        if let Err(error) = spawned {
            let _ = failed.send(Finding::Failed(format!(
                "The filter could not be started: {error}"
            )));
        }
        Self { cancel, answer }
    }

    /// The answer, once it is there.
    pub(super) fn poll(&self) -> Option<Finding> {
        match self.answer.try_recv() {
            Ok(finding) => Some(finding),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Finding::Failed("The filter stopped before its end.".into()))
            }
        }
    }

    /// Wait for the answer, in a test that steps the workspace.
    #[cfg(test)]
    pub(super) fn wait(&self) -> Finding {
        self.answer
            .recv_timeout(std::time::Duration::from_secs(60))
            .expect("the filter answers")
    }
}

fn find(
    rules: Result<FilterRules, Problem>,
    leaves: Vec<(u32, FilterRule)>,
    document: Option<(Arc<PreparedDocument>, u64)>,
    cancel: &CancellationToken,
) -> Finding {
    let rules = match rules {
        Ok(rules) => rules,
        Err(problem) => return Finding::Problem(problem),
    };
    let program = match FilterProgram::compile(&rules) {
        Ok(program) => program,
        Err(error) => return Finding::Problem(problem(error, &leaves)),
    };
    let Some((document, generation)) = document else {
        return Finding::Valid;
    };
    match Preview::find(&program, document, generation, cancel) {
        Ok(preview) => Finding::Preview(Box::new(preview)),
        Err(error) => Finding::Failed(native_path::archive_error(&error)),
    }
}

/// The line of the list an error is about. The error names a rule by its
/// place in the file, so the first rule that fails alone is the one.
fn problem(error: FilterError, leaves: &[(u32, FilterRule)]) -> Problem {
    let FilterError::Rule { reason, .. } = error else {
        let reason = error.to_string();
        return Problem { key: None, reason };
    };
    let key = leaves
        .iter()
        .find(|(_, rule)| FilterProgram::compile(&FilterRules::new(rule.clone(), None)).is_err())
        .map(|(key, _)| *key);
    Problem { key, reason }
}

/// The exact items the rules take from one state of a document.
pub(super) struct Preview {
    document: Arc<PreparedDocument>,
    selection: FilterSelection,
    /// The folders taken whole, as the list names them, with a slash at the
    /// end.
    folders: BTreeSet<String>,
    /// The folders an outline must show open, so that every item outside
    /// `folders` has a row.
    open: BTreeSet<String>,
    /// The taken entries of the opened archive. Staged files are not in it
    /// before the next save.
    archive_entries: usize,
    #[cfg(target_os = "macos")]
    pub(super) includes_hidden: bool,
}

/// The rows of the list that stand for what a filter takes.
pub(super) struct Marked {
    pub entries: BTreeSet<EntryId>,
    pub folders: BTreeSet<String>,
    pub staged: BTreeSet<String>,
    /// The first of these rows.
    pub first: Option<(usize, RowKey)>,
    /// Whether everything the filter takes is in them.
    pub complete: bool,
}

impl Marked {
    fn has(&self, key: &RowKey) -> bool {
        match key {
            RowKey::Entry(id) => self.entries.contains(id),
            RowKey::Folder(path) => self.folders.contains(path),
            RowKey::Staged(path) => self.staged.contains(path),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len() + self.folders.len() + self.staged.len()
    }
}

/// One line of the list of affected entries.
pub(super) struct Line {
    pub path: String,
    pub kind: String,
    pub size: Option<u64>,
    /// Why it is in this list.
    pub reason: String,
}

/// `path` as a folder of the list.
fn folder(path: &str) -> String {
    format!("{}/", path.trim_end_matches('/'))
}

/// The folders around `path`, the outermost first.
fn around(path: &str) -> impl Iterator<Item = &str> {
    path.trim_end_matches('/')
        .match_indices('/')
        .map(|(offset, _)| &path[..=offset])
}

/// The path of `item` in the list, and whether it is a folder.
fn item_path<'a>(document: &'a PreparedDocument, item: &'a ArchiveItem) -> (&'a str, bool) {
    match item {
        ArchiveItem::Entry(id) => document.snapshot.entry(*id).map_or(("", false), |entry| {
            (entry.name.display.as_str(), entry.is_directory)
        }),
        ArchiveItem::Added(path) | ArchiveItem::Copied(path) | ArchiveItem::NewFolder(path) => {
            (path, path.ends_with('/'))
        }
    }
}

impl Preview {
    fn find(
        program: &FilterProgram,
        document: Arc<PreparedDocument>,
        generation: u64,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let selection = filter_archive(
            program,
            &document.source,
            document.edits.changes(),
            &FilterClock::system(),
            generation,
            cancel,
        )?;
        let mut folders = BTreeSet::new();
        let mut archive_entries = 0;
        #[cfg(target_os = "macos")]
        let mut includes_hidden = false;
        for item in selection.items() {
            check_cancel(cancel)?;
            let (path, is_folder) = item_path(&document, &item.item);
            #[cfg(target_os = "macos")]
            {
                includes_hidden |= arcforge_core::archive::is_hidden_archive_path(path);
            }
            if is_folder {
                folders.insert(folder(path));
            }
            if matches!(item.item, ArchiveItem::Entry(_)) {
                archive_entries += 1;
            }
        }
        folders.extend(selection.implied_folders().iter().map(|path| folder(path)));
        // A folder the list names in another way, as in "a//b", is left to
        // what it contains.
        folders.retain(|path| document.folders.binary_search(path).is_ok());
        let mut open = BTreeSet::new();
        let mut show = |path: &str| {
            if !around(path).any(|around| folders.contains(around)) {
                for around in around(path) {
                    if !open.contains(around) {
                        open.insert(around.to_owned());
                    }
                }
            }
        };
        for item in selection.items() {
            check_cancel(cancel)?;
            show(item_path(&document, &item.item).0);
        }
        for path in &folders {
            check_cancel(cancel)?;
            show(path);
        }
        Ok(Self {
            document,
            selection,
            folders,
            open,
            archive_entries,
            #[cfg(target_os = "macos")]
            includes_hidden,
        })
    }

    /// The entry a row of the list shows for `item`.
    fn entry(&self, item: &ArchiveItem) -> Option<&ArchiveEntry> {
        match item {
            ArchiveItem::Entry(id) => self.document.snapshot.entry(*id),
            ArchiveItem::Added(path) | ArchiveItem::Copied(path) => {
                let staged = &self.document.staged;
                let at = staged
                    .binary_search_by(|entry| entry.name.display.as_str().cmp(path))
                    .ok()?;
                staged.get(at)
            }
            ArchiveItem::NewFolder(_) => None,
        }
    }

    pub(super) fn counts(&self) -> FilterCounts {
        self.selection.counts()
    }

    pub(super) fn archive_entries(&self) -> usize {
        self.archive_entries
    }

    pub(super) fn is_empty(&self) -> bool {
        self.selection.is_empty()
    }

    /// The folders of the list that must be open to show every taken item.
    pub(super) fn open(&self) -> &BTreeSet<String> {
        &self.open
    }

    pub(super) fn is_of(&self, document: &Arc<PreparedDocument>) -> bool {
        Arc::ptr_eq(&self.document, document)
    }

    /// The taken entries, if the document is still in its state number
    /// `generation`.
    pub(super) fn entries(&self, generation: u64) -> Result<BTreeSet<EntryId>, ArchiveError> {
        self.selection
            .entries(&FilterScope::new(&self.document.source, generation))
    }

    /// The number of the state this preview is for.
    pub(super) fn generation(&self) -> u64 {
        self.selection.scope().generation
    }

    /// The taken folders, with a slash at the end.
    pub(super) fn folders(&self) -> &BTreeSet<String> {
        &self.folders
    }

    /// Refuse a document that is not in its state number `generation` any
    /// more.
    pub(super) fn check(&self, generation: u64) -> Result<(), ArchiveError> {
        self.selection
            .check(&FilterScope::new(&self.document.source, generation))
    }

    /// The rows among `rows` that stand for what the filter takes, or `None`
    /// when stopped. A list can have a million rows, so the window does not
    /// look for them itself.
    pub(super) fn mark(&self, rows: &[ViewRow], cancel: &CancellationToken) -> Option<Marked> {
        let entries = self.entries(self.generation()).ok()?;
        let staged = self.staged();
        let mut marked = Marked {
            entries: BTreeSet::new(),
            folders: BTreeSet::new(),
            staged: BTreeSet::new(),
            first: None,
            complete: false,
        };
        let mut own = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            if index % 4096 == 0 && cancel.is_cancelled() {
                return None;
            }
            let key = row_key(&self.document, *row);
            let taken = match &key {
                RowKey::Entry(id) => entries.contains(id),
                RowKey::Folder(path) => self.folders.contains(path),
                RowKey::Staged(path) => staged.contains(path),
            };
            if !taken {
                continue;
            }
            if marked.first.is_none() {
                marked.first = Some((index, key.clone()));
            }
            match key {
                RowKey::Entry(id) => own.push(id),
                RowKey::Folder(path) => {
                    marked.folders.insert(path);
                }
                RowKey::Staged(path) => {
                    marked.staged.insert(path);
                }
            }
        }
        marked.entries = own.into_iter().collect();
        marked.complete = self.is_shown_by(&marked);
        Some(marked)
    }

    /// The taken files and folders that the next save adds.
    pub(super) fn staged(&self) -> BTreeSet<String> {
        self.selection
            .items()
            .iter()
            .filter_map(|item| match &item.item {
                ArchiveItem::Added(path) | ArchiveItem::Copied(path) => Some(path.to_string()),
                _ => None,
            })
            .collect()
    }

    /// Whether these rows stand for exactly what the filter takes.
    fn is_shown_by(&self, marked: &Marked) -> bool {
        let selected = |key: &RowKey| marked.has(key);
        self.selection.items().iter().all(|item| {
            let (path, is_folder) = item_path(&self.document, &item.item);
            let own = match &item.item {
                ArchiveItem::Entry(id) => selected(&RowKey::Entry(*id)),
                ArchiveItem::Added(path) | ArchiveItem::Copied(path) => {
                    selected(&RowKey::Staged(path.to_string()))
                }
                ArchiveItem::NewFolder(_) => false,
            };
            own || is_folder && selected(&RowKey::Folder(folder(path)))
                || around(path).any(|folder| {
                    self.folders.contains(folder) && selected(&RowKey::Folder(folder.to_owned()))
                })
        })
    }

    /// The number of lines: every taken item, then the folders taken whole
    /// that have no entry of their own.
    pub(super) fn len(&self) -> usize {
        self.selection.items().len() + self.selection.implied_folders().len()
    }

    pub(super) fn line(&self, at: usize) -> Option<Line> {
        let items = self.selection.items();
        let Some(item) = items.get(at) else {
            let path = self.selection.implied_folders().get(at - items.len())?;
            return Some(Line {
                path: format!("{path}/"),
                kind: "Folder".into(),
                size: None,
                reason: "All of it is taken".into(),
            });
        };
        let reason = item
            .folder
            .and_then(|folder| self.selection.matched_folders().get(folder))
            .map_or_else(|| "Matches".into(), |folder| format!("In {}", folder.path));
        Some(self.described(&item.item, reason))
    }

    pub(super) fn undecided(&self) -> usize {
        self.selection.undecided().len()
    }

    pub(super) fn undecided_line(&self, at: usize) -> Option<Line> {
        let item = self.selection.undecided().get(at)?;
        let reason = format!("No {}", MissingValue::names(&item.missing));
        Some(self.described(&item.item, reason))
    }

    fn described(&self, item: &ArchiveItem, reason: String) -> Line {
        let (path, is_folder) = item_path(&self.document, item);
        let entry = self.entry(item);
        Line {
            path: path.to_owned(),
            kind: match entry {
                _ if is_folder => "Folder".into(),
                Some(entry) => super::entry_kind(entry),
                None => "File".into(),
            },
            size: entry
                .filter(|_| !is_folder)
                .and_then(ArchiveEntry::recorded_size),
            reason,
        }
    }
}
