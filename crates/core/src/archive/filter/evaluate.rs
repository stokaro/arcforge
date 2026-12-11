//! Run a compiled filter over the paths of a document.

use std::borrow::Cow;
use std::collections::HashMap;

use unicode_normalization::{IsNormalized, UnicodeNormalization as _, is_nfc_quick};

use super::super::{ArchiveError, CancellationToken, ModifiedTime};
use super::program::{Facts, FilterClock, FilterProgram, Holder, NO_NAME, NOT_FOR_FOLDERS, Truth};
use super::rules::FilterKind;

/// Most entries and folders one filter looks at. The state kept for each is
/// a few words, far less than the listing itself takes.
pub const MAX_FILTER_CANDIDATES: usize = 10_000_000;

/// One entry of a document, or one planned input.
pub(super) struct Candidate<'a> {
    /// The path as the document shows it, also for a name that cannot be
    /// read for certain.
    pub path: Cow<'a, str>,
    /// The document's name for the entry is certain, or at least the one
    /// reading the user sees.
    pub named: bool,
    pub kind: FilterKind,
    pub size: Option<u64>,
    pub modified: ModifiedTime,
}

/// What the filter decided about one entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Verdict {
    /// The include rule is not true of it.
    Unmatched,
    /// The exclude rule is true of it.
    Excluded,
    /// A value the answer needs is missing; bits of [`super::program`].
    Undecided(u8),
    /// A folder the filter matches, with something in it that stays out.
    Partial,
    /// Taken because the include rule is true of the entry itself.
    Matched,
    /// Taken because the rule is true of this folder above it, by its
    /// position in [`Evaluation::folders`].
    Inside(u32),
}

impl Verdict {
    pub fn taken(self) -> bool {
        matches!(self, Self::Matched | Self::Inside(_))
    }
}

pub(super) struct FolderVerdict {
    /// Without a slash at the end, composed, as the rules read it.
    pub path: String,
    /// What was decided about the folder as a whole.
    pub verdict: Verdict,
    /// An entry of the document is the folder's own record.
    pub recorded: bool,
}

pub(super) struct Evaluation {
    /// One verdict for each candidate, in their order.
    pub verdicts: Vec<Verdict>,
    /// The folders that a verdict names, and those without a record that
    /// are taken whole. The key is the position [`Verdict::Inside`] has.
    pub folders: HashMap<u32, FolderVerdict>,
}

/// No folder: the archive's root.
const ROOT: u32 = u32::MAX;

struct Folder<'a> {
    parent: u32,
    name: &'a str,
    path: &'a str,
    /// The patterns that match the folder, and those that match it or a
    /// folder above it.
    own: u128,
    chain: u128,
    /// This folder or the closest one above it whose rules can take what it
    /// contains.
    holder: u32,
    recorded: bool,
    /// Holds something that is not a folder, at any depth.
    holds_files: bool,
    /// Something in it stays out of the operation.
    partial: bool,
}

/// `path` as the rules compare it: composed, and without the slashes that
/// separate nothing.
fn canonical(path: &str) -> Cow<'_, str> {
    let trimmed = path.trim_matches('/');
    let composed = match is_nfc_quick(trimmed.chars()) {
        IsNormalized::Yes => Cow::Borrowed(trimmed),
        _ => Cow::Owned(trimmed.nfc().collect::<String>()),
    };
    if !composed.contains("//") {
        return composed;
    }
    Cow::Owned(
        composed
            .split('/')
            .filter(|component| !component.is_empty())
            .collect::<Vec<_>>()
            .join("/"),
    )
}

fn last_component(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

fn too_many() -> ArchiveError {
    ArchiveError::LimitExceeded(format!(
        "a filter looks at no more than {MAX_FILTER_CANDIDATES} files and folders"
    ))
}

/// The folders of every path, each after the folder it is in.
struct Tree<'a> {
    folders: Vec<Folder<'a>>,
    index: HashMap<(u32, &'a str), u32>,
    limit: usize,
}

impl<'a> Tree<'a> {
    /// The folder at `path` with those above it, added when they are new.
    fn folder(&mut self, path: &'a str, cancel: &CancellationToken) -> Result<u32, ArchiveError> {
        let mut parent = ROOT;
        let mut end = 0;
        for name in path.split('/') {
            let start = if end == 0 { 0 } else { end + 1 };
            end = start + name.len();
            parent = match self.index.get(&(parent, name)) {
                Some(&found) => found,
                None => {
                    cancel.check()?;
                    if self.folders.len() >= self.limit {
                        return Err(too_many());
                    }
                    let added = self.folders.len() as u32;
                    self.index.insert((parent, name), added);
                    self.folders.push(Folder {
                        parent,
                        name,
                        path: &path[..end],
                        own: 0,
                        chain: 0,
                        holder: ROOT,
                        recorded: false,
                        holds_files: false,
                        partial: false,
                    });
                    added
                }
            };
        }
        Ok(parent)
    }
}

pub(super) fn evaluate(
    program: &FilterProgram,
    clock: &FilterClock,
    candidates: &[Candidate<'_>],
    cancel: &CancellationToken,
) -> Result<Evaluation, ArchiveError> {
    evaluate_within(program, clock, candidates, MAX_FILTER_CANDIDATES, cancel)
}

pub(super) fn evaluate_within(
    program: &FilterProgram,
    clock: &FilterClock,
    candidates: &[Candidate<'_>],
    limit: usize,
    cancel: &CancellationToken,
) -> Result<Evaluation, ArchiveError> {
    cancel.check()?;
    let limit = limit
        .checked_sub(candidates.len())
        .ok_or_else(too_many)?
        .min(ROOT as usize);
    let mut paths = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        cancel.check()?;
        paths.push(canonical(&candidate.path));
    }
    let mut tree = Tree {
        folders: Vec::new(),
        index: HashMap::new(),
        limit,
    };
    // The folder of each entry: itself for a folder, and the one it is in
    // for anything else.
    let mut places = Vec::with_capacity(candidates.len());
    for (candidate, path) in candidates.iter().zip(&paths) {
        cancel.check()?;
        let folder = if path.is_empty() {
            ROOT
        } else if candidate.kind == FilterKind::Folder {
            let folder = tree.folder(path, cancel)?;
            tree.folders[folder as usize].recorded = true;
            folder
        } else {
            let folder = match path.rsplit_once('/') {
                Some((parent, _)) => tree.folder(parent, cancel)?,
                None => ROOT,
            };
            if folder != ROOT {
                tree.folders[folder as usize].holds_files = true;
            }
            folder
        };
        places.push(folder);
    }
    let mut folders = tree.folders;
    drop(tree.index);
    let mut run = program.run(clock);
    // Parents come before what they contain, so one pass up and one down
    // are enough.
    for index in (0..folders.len()).rev() {
        let Folder {
            parent,
            holds_files,
            ..
        } = folders[index];
        if parent != ROOT {
            folders[parent as usize].holds_files |= holds_files;
        }
    }
    for index in 0..folders.len() {
        cancel.check()?;
        let (above, holder) = match folders[index].parent {
            ROOT => (0, ROOT),
            parent => {
                let parent = &folders[parent as usize];
                (parent.chain, parent.holder)
            }
        };
        let folder = &mut folders[index];
        folder.own = run.texts(folder.name, folder.path, true);
        folder.chain = folder.own | above;
        folder.holder = if run.selects_contents(folder.own) {
            index as u32
        } else {
            holder
        };
    }
    let folder_kind = |folder: &Folder<'_>| {
        if folder.holds_files {
            FilterKind::Folder
        } else {
            FilterKind::EmptyFolder
        }
    };
    let decide = |run: &super::program::Run<'_>, facts: &Facts, mut above: u32| {
        // The entry itself first, then the folders that hold it, from the
        // closest one out.
        let mut include = run.include(facts, None);
        let mut exclude = run.exclude(facts, None);
        let mut by = None;
        let open =
            |include, exclude| include != Truth::Yes || program.excludes() && exclude != Truth::Yes;
        // Which folder holds an entry without a certain name is not certain.
        let through = |truth| match truth {
            Truth::Yes if facts.own.is_none() => Truth::Unknown(NO_NAME),
            truth => truth,
        };
        while above != ROOT && open(include, exclude) {
            cancel.check()?;
            let holder = &folders[above as usize];
            let as_holder = Holder {
                kind: folder_kind(holder),
                own: holder.own,
            };
            if include != Truth::Yes {
                include = include.or(through(run.include(facts, Some(as_holder))));
                if include == Truth::Yes {
                    by = Some(above);
                }
            }
            exclude = exclude.or(through(run.exclude(facts, Some(as_holder))));
            above = match holder.parent {
                ROOT => ROOT,
                parent => folders[parent as usize].holder,
            };
        }
        Ok::<_, ArchiveError>(match (include, exclude) {
            (Truth::No, _) | (Truth::Unknown(NOT_FOR_FOLDERS), _) => Verdict::Unmatched,
            (_, Truth::Yes) => Verdict::Excluded,
            (Truth::Unknown(missing), Truth::Unknown(also)) => {
                Verdict::Undecided((missing | also) & !NOT_FOR_FOLDERS)
            }
            (Truth::Unknown(missing), _) => Verdict::Undecided(missing & !NOT_FOR_FOLDERS),
            // A size or a date says nothing about a folder, so excluding by
            // one does not keep the folder out.
            (Truth::Yes, Truth::Unknown(missing)) if missing != NOT_FOR_FOLDERS => {
                Verdict::Undecided(missing & !NOT_FOR_FOLDERS)
            }
            (Truth::Yes, _) => by.map_or(Verdict::Matched, Verdict::Inside),
        })
    };
    let mut verdicts = Vec::with_capacity(candidates.len());
    for ((candidate, path), &place) in candidates.iter().zip(&paths).zip(&places) {
        cancel.check()?;
        let folder = candidate.kind == FilterKind::Folder && place != ROOT;
        let named = candidate.named && !path.is_empty();
        if folder && named {
            // Decided with the folders below, which know what they hold.
            verdicts.push(Verdict::Unmatched);
            continue;
        }
        let own = named.then(|| run.texts(last_component(path), path, false));
        let (above, holder) = match place {
            ROOT => (0, ROOT),
            folder => {
                let folder = &folders[folder as usize];
                (folder.chain, folder.holder)
            }
        };
        let facts = Facts {
            kind: if folder {
                folder_kind(&folders[place as usize])
            } else {
                candidate.kind
            },
            own,
            chain: own.unwrap_or(0) | above,
            size: candidate.size,
            modified: program
                .uses_dates
                .then(|| clock.seconds(candidate.modified))
                .flatten(),
        };
        verdicts.push(decide(&run, &facts, holder)?);
    }
    let mut folder_verdicts = Vec::with_capacity(folders.len());
    for folder in &folders {
        cancel.check()?;
        let facts = Facts {
            kind: folder_kind(folder),
            own: Some(folder.own),
            chain: folder.chain,
            size: None,
            modified: None,
        };
        let holder = match folder.parent {
            ROOT => ROOT,
            parent => folders[parent as usize].holder,
        };
        folder_verdicts.push(decide(&run, &facts, holder)?);
    }
    for ((candidate, verdict), &place) in candidates.iter().zip(&verdicts).zip(&places) {
        let decided_below = candidate.kind == FilterKind::Folder && candidate.named;
        if place != ROOT && !decided_below && !verdict.taken() {
            folders[place as usize].partial = true;
        }
    }
    // A folder is taken only with everything in it: from the inside out.
    for index in (0..folders.len()).rev() {
        if folders[index].partial && folder_verdicts[index].taken() {
            folder_verdicts[index] = Verdict::Partial;
        }
        let parent = folders[index].parent;
        if parent != ROOT && !folder_verdicts[index].taken() {
            folders[parent as usize].partial = true;
        }
    }
    let mut named = HashMap::new();
    let mut name = |index: u32| {
        named.entry(index).or_insert_with(|| {
            let folder = &folders[index as usize];
            FolderVerdict {
                path: folder.path.to_owned(),
                verdict: folder_verdicts[index as usize],
                recorded: folder.recorded,
            }
        });
    };
    for ((candidate, verdict), &place) in candidates.iter().zip(&mut verdicts).zip(&places) {
        cancel.check()?;
        if candidate.kind == FilterKind::Folder && place != ROOT {
            if candidate.named {
                *verdict = folder_verdicts[place as usize];
            } else if verdict.taken() && folders[place as usize].partial {
                *verdict = Verdict::Partial;
            }
            if *verdict == Verdict::Matched {
                name(place);
            }
        }
        if let Verdict::Inside(folder) = *verdict {
            name(folder);
        }
    }
    for (index, folder) in folders.iter().enumerate() {
        cancel.check()?;
        let verdict = folder_verdicts[index];
        if !folder.recorded && verdict.taken() {
            name(index as u32);
            if let Verdict::Inside(by) = verdict {
                name(by);
            }
        }
    }
    Ok(Evaluation {
        verdicts,
        folders: named,
    })
}
