//! Filters: rules that choose the entries of an operation (#47).
//!
//! A [`FilterRules`] value is what files and settings store. Compiling it
//! gives a [`FilterProgram`], and [`filter_archive`] runs the program over a
//! document and names the exact entries it takes. The GUI and the CLI call
//! the same function, so one filter gives the same entry IDs in both. The
//! search field of a window is something else: it hides rows and chooses
//! nothing.
//!
//! What a filter takes:
//!
//! - **Paths** start at the archive's root, without a slash at either end,
//!   and use `/` on every system. For files on disk the path is the one the
//!   file gets in the archive. Slashes that separate nothing do not count.
//! - **Folders** bring in what they contain: a name, path or kind rule that
//!   is true of a folder is true of everything in it. A group is tried as a
//!   whole on the entry and on each folder above it, so "folder" and "name
//!   is build" must be true of the same one. The size and the date are
//!   always those of the entry itself.
//! - **`none`** looks at the whole path: an entry is out when the name or
//!   path rule is true of it or of any folder above it. "Not *.txt" thus
//!   never takes a text file through the folder it is in.
//! - **A folder is taken only whole.** When anything in it stays out, its
//!   own record stays out too.
//! - **Case** does not matter unless the rule says so. Letters are compared
//!   by Unicode simple case folding, the same on every system.
//! - **Unicode** text is compared composed (NFC), so a name from macOS and
//!   the same name from Linux are equal.
//! - **Any character** may be in a name, a newline too: `*`, `?` and `.`
//!   match it, and `^` and `$` are the ends of the name, not of a line.
//! - **Duplicate names** are separate entries. A result has entry IDs.
//! - **Missing values** choose nothing. An entry without a date is neither
//!   older than a day nor, in `none`, not older: it is undecided, stays out
//!   and is listed. The same holds for an unknown size, for a name that
//!   cannot be read or that the archive records in two ways, and for an
//!   exclude rule that cannot be answered. A size and a date say nothing
//!   about a folder: such a rule never takes a folder, and excluding by one
//!   does not keep a folder out.
//! - **Dates** without a time zone are on this computer's clock, as are the
//!   MS-DOS times of a ZIP.

mod evaluate;
mod gitignore;
mod inputs;
mod pattern;
mod program;
mod rules;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

pub use evaluate::MAX_FILTER_CANDIDATES;
pub use inputs::InputFilter;
pub use program::{FilterClock, FilterProgram};
pub use rules::{
    DateRule, DateTest, FILTER_VERSION, FilterError, FilterKind, FilterRule, FilterRules,
    MAX_FILTER_BYTES, MAX_FILTER_DEPTH, MAX_FILTER_RULES, MAX_PATTERN_BYTES, SizeRule, SizeTest,
    TextRule, TextTest,
};

use super::editing::effective_name;
use super::{
    ArchiveEdits, ArchiveEntry, ArchiveError, ArchiveItem, ArchiveSnapshot, CancellationToken,
    EntryId, EntryKind, ModifiedTime, NameProvenance, NameState,
};
use evaluate::{Candidate, Evaluation, Verdict, evaluate};

/// The state of a document that a selection belongs to.
///
/// `generation` is the caller's own count: the desktop raises it when names,
/// staged changes or the archive change. A reinterpretation of the names
/// keeps the snapshot, so the count is what tells the two apart.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FilterScope {
    pub snapshot: String,
    pub metadata_revision: String,
    pub generation: u64,
}

impl FilterScope {
    pub fn new(snapshot: &ArchiveSnapshot, generation: u64) -> Self {
        Self {
            snapshot: snapshot.id.clone(),
            metadata_revision: snapshot.metadata_revision.clone(),
            generation,
        }
    }
}

/// A folder the include rule is true of.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MatchedFolder {
    /// Without a slash at the end.
    pub path: String,
    /// The entries taken because they are in it, not its own record.
    pub contents: usize,
}

/// An item the filter takes.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FilteredItem {
    pub item: ArchiveItem,
    /// The position in [`FilterSelection::matched_folders`] of the folder
    /// that brought it in. `None` when the rules are true of it itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<usize>,
}

/// A value a rule needs and the archive does not have.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MissingValue {
    /// The name cannot be read, or the archive records two names.
    Name,
    Size,
    Date,
}

impl MissingValue {
    /// "size" or "size and date", for a sentence.
    pub fn names(missing: &[Self]) -> String {
        missing
            .iter()
            .map(|value| match value {
                Self::Name => "readable name",
                Self::Size => "size",
                Self::Date => "date",
            })
            .collect::<Vec<_>>()
            .join(" and ")
    }
}

/// An entry that stays out because a value is missing.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct UndecidedItem {
    pub item: ArchiveItem,
    pub missing: Vec<MissingValue>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct FilterCounts {
    /// Files and links taken.
    pub files: usize,
    /// Folders taken with everything in them, with or without a record.
    pub folders: usize,
    /// Of the files, those the rules are true of themselves.
    pub matched_files: usize,
    /// Folders the rules are true of, also those not taken whole.
    pub matched_folders: usize,
    /// Of the files, those taken because a folder above them matches.
    pub files_through_folders: usize,
    /// Uncompressed size of the files, as far as it is known.
    pub bytes: u64,
    pub unknown_sizes: usize,
    pub undecided: usize,
    /// Matched folder records that stay because something in them does.
    pub partial_folders: usize,
}

/// The exact set of items a filter takes from one state of a document.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FilterSelection {
    scope: FilterScope,
    counts: FilterCounts,
    matched_folders: Vec<MatchedFolder>,
    items: Vec<FilteredItem>,
    undecided: Vec<UndecidedItem>,
    /// Folders without a record that are taken whole, without a slash at
    /// the end. Their contents are in `items`.
    implied_folders: Vec<String>,
}

impl FilterSelection {
    pub fn scope(&self) -> &FilterScope {
        &self.scope
    }

    /// Whether this is what the filter takes from `current`.
    pub fn check(&self, current: &FilterScope) -> Result<(), ArchiveError> {
        if &self.scope == current {
            Ok(())
        } else {
            Err(ArchiveError::StaleSelection)
        }
    }

    /// The archive's own entries for an operation on `current`: the matched
    /// ones and those in matched folders. Refused when the document changed
    /// after the filter ran.
    pub fn entries(&self, current: &FilterScope) -> Result<BTreeSet<EntryId>, ArchiveError> {
        self.check(current)?;
        Ok(self
            .items
            .iter()
            .filter_map(|taken| match taken.item {
                ArchiveItem::Entry(id) => Some(id),
                _ => None,
            })
            .collect())
    }

    pub fn counts(&self) -> FilterCounts {
        self.counts
    }

    /// Every item taken, for a list: saved entries in the archive's order,
    /// then staged ones. An operation uses [`Self::entries`], which checks
    /// the document.
    pub fn items(&self) -> &[FilteredItem] {
        &self.items
    }

    pub fn matched_folders(&self) -> &[MatchedFolder] {
        &self.matched_folders
    }

    pub fn implied_folders(&self) -> &[String] {
        &self.implied_folders
    }

    pub fn undecided(&self) -> &[UndecidedItem] {
        &self.undecided
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

fn kind_of(entry: &ArchiveEntry) -> FilterKind {
    match entry.kind {
        _ if entry.is_directory => FilterKind::Folder,
        EntryKind::Directory => FilterKind::Folder,
        EntryKind::File => FilterKind::File,
        EntryKind::Symlink => FilterKind::Link,
        EntryKind::Special => FilterKind::Special,
    }
}

/// The path of `entry` in the document. A name that cannot be read is shown
/// as escaped bytes, without its slashes; its folders are read from the bytes
/// all the same, so a folder that holds it is not taken for an empty one.
fn path_of<'a>(entry: &'a ArchiveEntry, edits: &ArchiveEdits<'a>) -> Cow<'a, str> {
    let name = effective_name(entry, edits);
    if entry.name.provenance != NameProvenance::EscapedBytes || name != entry.name.display {
        return Cow::Borrowed(name);
    }
    let bytes: Option<Vec<u8>> = entry
        .raw_name_hex
        .as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect();
    match bytes {
        Some(bytes) if !bytes.is_empty() => {
            Cow::Owned(String::from_utf8_lossy(&bytes).into_owned())
        }
        _ => Cow::Borrowed(name),
    }
}

/// Run `program` over the document `snapshot` with its staged `edits`: the
/// names are the ones the next save writes, removed entries are gone and
/// staged files are there. `generation` is the caller's count of the
/// document's changes; see [`FilterScope`].
///
/// This reads no file. It goes through every entry, so call it on a worker.
pub fn filter_archive(
    program: &FilterProgram,
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    clock: &FilterClock,
    generation: u64,
    cancel: &CancellationToken,
) -> Result<FilterSelection, ArchiveError> {
    let mut items = Vec::new();
    let mut candidates = Vec::new();
    for entry in &snapshot.entries {
        cancel.check()?;
        if edits.removed.contains(&entry.id) {
            continue;
        }
        let renamed = edits.renamed.contains_key(&entry.id) || edits.utf8.contains_key(&entry.id);
        let (size, modified) = match edits.files.replaced.get(&entry.id) {
            Some(input) => (Some(input.size), input.modified_time()),
            None => (entry.recorded_size(), entry.modified_time),
        };
        items.push(ArchiveItem::Entry(entry.id));
        candidates.push(Candidate {
            path: path_of(entry, &edits),
            named: renamed
                || matches!(
                    entry.name.state,
                    NameState::Resolved | NameState::Provisional
                ),
            kind: kind_of(entry),
            size,
            modified,
        });
    }
    for (path, &id) in &edits.files.copied {
        cancel.check()?;
        let entry = snapshot.entry(id).ok_or(ArchiveError::EntryNotFound(id))?;
        items.push(ArchiveItem::Copied(path.clone()));
        candidates.push(Candidate {
            path: Cow::Borrowed(path),
            named: true,
            kind: kind_of(entry),
            size: entry.recorded_size(),
            modified: entry.modified_time,
        });
    }
    for (path, input) in &edits.files.added {
        cancel.check()?;
        items.push(ArchiveItem::Added(path.clone()));
        candidates.push(Candidate {
            path: Cow::Borrowed(path),
            named: true,
            kind: if input.directory {
                FilterKind::Folder
            } else {
                FilterKind::File
            },
            size: Some(input.size),
            modified: input.modified_time(),
        });
    }
    for path in edits.new_folders {
        cancel.check()?;
        items.push(ArchiveItem::NewFolder(path.clone()));
        candidates.push(Candidate {
            path: Cow::Borrowed(path),
            named: true,
            kind: FilterKind::Folder,
            size: None,
            modified: ModifiedTime::default(),
        });
    }
    let evaluation = evaluate(program, clock, &candidates, cancel)?;
    selection(
        FilterScope::new(snapshot, generation),
        items,
        &candidates,
        evaluation,
        cancel,
    )
}

fn missing(bits: u8) -> Vec<MissingValue> {
    [
        (program::NO_NAME, MissingValue::Name),
        (program::NO_SIZE, MissingValue::Size),
        (program::NO_DATE, MissingValue::Date),
    ]
    .into_iter()
    .filter(|(bit, _)| bits & bit != 0)
    .map(|(_, value)| value)
    .collect()
}

fn selection(
    scope: FilterScope,
    items: Vec<ArchiveItem>,
    candidates: &[Candidate<'_>],
    evaluation: Evaluation,
    cancel: &CancellationToken,
) -> Result<FilterSelection, ArchiveError> {
    let Evaluation { verdicts, folders } = evaluation;
    let mut counts = FilterCounts::default();
    let mut implied_folders: Vec<String> = folders
        .values()
        .filter(|folder| !folder.recorded && folder.verdict.taken())
        .map(|folder| folder.path.clone())
        .collect();
    implied_folders.sort_unstable();
    counts.folders = implied_folders.len();
    // Matched folders in the order of their paths, and where each went.
    let mut brought: BTreeMap<u32, usize> = BTreeMap::new();
    for verdict in &verdicts {
        if let Verdict::Inside(folder) = verdict {
            *brought.entry(*folder).or_default() += 1;
        }
    }
    let mut matched: Vec<(String, u32)> = folders
        .into_iter()
        .filter(|(index, folder)| folder.verdict == Verdict::Matched || brought.contains_key(index))
        .map(|(index, folder)| (folder.path, index))
        .collect();
    matched.sort_unstable();
    cancel.check()?;
    let positions: BTreeMap<u32, usize> = matched
        .iter()
        .enumerate()
        .map(|(position, (_, index))| (*index, position))
        .collect();
    let matched_folders: Vec<_> = matched
        .into_iter()
        .map(|(path, index)| MatchedFolder {
            path,
            contents: brought.get(&index).copied().unwrap_or_default(),
        })
        .collect();
    counts.matched_folders = matched_folders.len();
    let mut taken = Vec::new();
    let mut undecided = Vec::new();
    for ((item, candidate), verdict) in items.into_iter().zip(candidates).zip(verdicts) {
        cancel.check()?;
        let folder = match verdict {
            Verdict::Matched => None,
            Verdict::Inside(folder) => Some(positions[&folder]),
            Verdict::Undecided(bits) => {
                undecided.push(UndecidedItem {
                    item,
                    missing: missing(bits),
                });
                continue;
            }
            Verdict::Partial => {
                counts.partial_folders += 1;
                continue;
            }
            Verdict::Unmatched | Verdict::Excluded => continue,
        };
        if candidate.kind == FilterKind::Folder {
            counts.folders += 1;
        } else {
            counts.files += 1;
            match folder {
                Some(_) => counts.files_through_folders += 1,
                None => counts.matched_files += 1,
            }
            match candidate.size {
                Some(size) => counts.bytes = counts.bytes.saturating_add(size),
                None => counts.unknown_sizes += 1,
            }
        }
        taken.push(FilteredItem { item, folder });
    }
    counts.undecided = undecided.len();
    Ok(FilterSelection {
        scope,
        counts,
        matched_folders,
        items: taken,
        undecided,
        implied_folders,
    })
}
