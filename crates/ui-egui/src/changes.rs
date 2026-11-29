//! Which rows the next save changes, for their markers and the Show Staged
//! Changes filter (#161).

use std::collections::{BTreeMap, BTreeSet};

use arcforge_core::archive::{
    ArchiveEntry, ArchiveError, ArchiveSnapshot, CancellationToken, EntryId,
};

use super::edits::EditHistory;

/// A rename or move the user staged, as shown at the changed row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum RowChange {
    /// The item kept its folder; `from` is its previous name.
    Renamed { from: String },
    /// The item left the folder `from` (ending in `/`, empty for the top
    /// level), or the previous path when its name changed too.
    Moved { from: String },
}

impl RowChange {
    pub fn describe(&self) -> String {
        match self {
            Self::Renamed { from } => format!("Renamed from {from}"),
            Self::Moved { from } if from.is_empty() => "Moved from the top level".into(),
            Self::Moved { from } => format!("Moved from {from}"),
        }
    }
}

/// The rows a staged rename or move changes. An item that only followed its
/// folder is not marked: the folder is.
#[derive(Clone, Debug, Default)]
pub(super) struct Changes {
    /// Archive entries the user renamed or moved.
    pub entries: BTreeMap<EntryId, RowChange>,
    /// Folders the user renamed or moved, by their new path ending in `/`.
    pub folders: BTreeMap<String, RowChange>,
    /// Folders with any staged change inside them, ending in `/`: a moved or
    /// renamed item, a copy or a new folder.
    pub containing: BTreeSet<String>,
}

impl Changes {
    pub fn compute(
        source: &ArchiveSnapshot,
        snapshot: &ArchiveSnapshot,
        edits: &EditHistory,
        staged: &[ArchiveEntry],
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let mut changes = Self::default();
        let mut moves = Vec::new();
        for &id in edits.changes().renamed.keys() {
            check(cancel)?;
            if edits.removed.contains(&id) {
                continue;
            }
            let (Some(old), Some(new)) = (source.entry(id), snapshot.entry(id)) else {
                continue;
            };
            let old = old.name.display.trim_end_matches('/');
            let new = new.name.display.trim_end_matches('/');
            if old != new {
                moves.push((
                    id,
                    old,
                    new,
                    snapshot.entry(id).is_some_and(|entry| entry.is_directory),
                ));
            }
        }
        if !moves.is_empty() {
            let relocations = Relocations::new(source, snapshot, edits, &moves, cancel)?;
            for &(id, old, new, directory) in &moves {
                check(cancel)?;
                let (old_parent, old_name) = split(old);
                let (new_parent, new_name) = split(new);
                if old_name == new_name && relocations.whole(old_parent, new_parent) {
                    continue;
                }
                let change = change(old, new, directory);
                changes.add_containing(new);
                changes.entries.insert(id, change);
            }
            for (old, new) in relocations.top() {
                check(cancel)?;
                changes.add_containing(new);
                changes
                    .folders
                    .insert(format!("{new}/"), change(old, new, true));
            }
        }
        for entry in staged {
            check(cancel)?;
            changes.add_containing(&entry.name.display);
        }
        for path in edits
            .new_folders()
            .iter()
            .chain(edits.files().copied.keys())
        {
            check(cancel)?;
            changes.add_containing(path.trim_end_matches('/'));
        }
        Ok(changes)
    }

    /// Record the folders above `path` as containing a change.
    fn add_containing(&mut self, path: &str) {
        let path = path.trim_end_matches('/');
        for (offset, _) in path.match_indices('/') {
            self.containing.insert(path[..=offset].to_owned());
        }
    }
}

fn check(cancel: &CancellationToken) -> Result<(), ArchiveError> {
    if cancel.is_cancelled() {
        Err(ArchiveError::Cancelled)
    } else {
        Ok(())
    }
}

/// A path's parent folder without its slash ("" at the top level) and name.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn change(old: &str, new: &str, directory: bool) -> RowChange {
    let (old_parent, old_name) = split(old);
    let (new_parent, new_name) = split(new);
    if old_parent == new_parent {
        let slash = if directory { "/" } else { "" };
        RowChange::Renamed {
            from: format!("{old_name}{slash}"),
        }
    } else if old_name == new_name {
        RowChange::Moved {
            from: if old_parent.is_empty() {
                String::new()
            } else {
                format!("{old_parent}/")
            },
        }
    } else {
        let slash = if directory { "/" } else { "" };
        RowChange::Moved {
            from: format!("{old}{slash}"),
        }
    }
}

/// Folders whose every archive entry moved together, so the folder itself
/// was moved or renamed.
struct Relocations<'a> {
    whole: BTreeMap<(&'a str, &'a str), bool>,
}

impl<'a> Relocations<'a> {
    fn new(
        source: &'a ArchiveSnapshot,
        snapshot: &'a ArchiveSnapshot,
        edits: &EditHistory,
        moves: &[(EntryId, &'a str, &'a str, bool)],
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        // Candidate folder pairs: strip the shared trailing names of each
        // move, so Docs/Images/logo.png -> Manual/Images/logo.png proposes
        // Docs/Images -> Manual/Images and Docs -> Manual.
        let mut candidates = BTreeSet::new();
        for &(_, old, new, _) in moves {
            let (mut old, mut new) = (old, new);
            loop {
                let (old_parent, old_name) = split(old);
                let (new_parent, new_name) = split(new);
                if old_name != new_name
                    || old_parent.is_empty()
                    || new_parent.is_empty()
                    || old_parent == new_parent
                {
                    break;
                }
                candidates.insert((old_parent, new_parent));
                (old, new) = (old_parent, new_parent);
            }
        }
        let mut sorted: Vec<(&str, EntryId)> = Vec::new();
        if !candidates.is_empty() {
            for entry in &source.entries {
                check(cancel)?;
                if !edits.removed.contains(&entry.id) {
                    sorted.push((entry.name.display.as_str(), entry.id));
                }
            }
            sorted.sort_unstable();
        }
        let mut whole = BTreeMap::new();
        for (old, new) in candidates {
            check(cancel)?;
            let prefix = format!("{old}/");
            let start = sorted.partition_point(|(path, _)| *path < prefix.as_str());
            let mut any = false;
            let all = sorted[start..]
                .iter()
                .take_while(|(path, _)| path.starts_with(&prefix))
                .all(|(path, id)| {
                    any = true;
                    snapshot.entry(*id).is_some_and(|entry| {
                        entry
                            .name
                            .display
                            .strip_prefix(new)
                            .and_then(|rest| rest.strip_prefix('/'))
                            == Some(&path[prefix.len()..])
                    })
                });
            whole.insert((old, new), any && all);
        }
        Ok(Self { whole })
    }

    fn whole(&self, old: &str, new: &str) -> bool {
        self.whole.get(&(old, new)).copied().unwrap_or(false)
    }

    /// Relocations that did not just follow their parent folder.
    fn top(&self) -> impl Iterator<Item = (&'a str, &'a str)> + '_ {
        self.whole
            .iter()
            .filter(|(_, whole)| **whole)
            .map(|(pair, _)| *pair)
            .filter(|(old, new)| {
                let (old_parent, old_name) = split(old);
                let (new_parent, new_name) = split(new);
                !(old_name == new_name && self.whole(old_parent, new_parent))
            })
    }
}
