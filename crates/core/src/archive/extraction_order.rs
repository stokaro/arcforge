//! Names given in the order of the entries (#1059).
//!
//! A whole TAR that goes into a new folder is written as it is read (#871),
//! so the name of an entry is needed before the later entries are known.
//! Then the first entry that wants a name gets it, and a later one gets a
//! number, also when the name is the later one's own. A plan of the same
//! extraction takes the entries in the same way, so that a dry run names the
//! outputs that the extraction writes. Every other extraction knows all names
//! first, and [`super::names::Namer`] leaves each name that fits to its entry.
//!
//! The outputs themselves hold most of what is needed here. Only names that
//! are not the archive's are kept beside them, so a TAR whose names all fit
//! takes no more time or memory than before.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use cap_std::fs::Dir;

use super::super::apple_double_index::{AppleDoubleLayout, apple_double_describes};
use super::super::native_names::native;
use super::disk_names::can_be_second;
use super::names::Numbers;
use super::{
    ArchiveError, ChangedName, EntryId, ExtractionLimits, NameProblem, NameRules, PathNode,
    add_output, charge_plan, join, split_path,
};

/// The path in the archive of an output that is written to another one.
#[derive(Clone, Debug)]
pub(super) struct ArchivePath {
    path: String,
    /// Why the last name is another one, or `None` when only a folder above
    /// has another name.
    problem: Option<NameProblem>,
}

/// An entry that gets a path.
#[derive(Clone, Copy)]
pub(super) struct Arrival<'a> {
    pub(super) id: EntryId,
    /// Its path in the archive, without a folder's last slash.
    pub(super) path: &'a str,
    pub(super) directory: bool,
    /// Whether it is a `._` file that is written as a file. Its name goes
    /// with the name of the item that it describes.
    pub(super) companion: bool,
}

/// The path that an entry got.
pub(super) struct Placed {
    pub(super) path: String,
    /// The folder has the record of another entry already, which the
    /// destination takes for the same folder.
    pub(super) again: bool,
}

/// What naming an entry has to respect.
pub(super) struct Naming<'a> {
    pub(super) rules: NameRules,
    pub(super) limits: &'a ExtractionLimits,
    pub(super) plan_bytes: &'a mut usize,
    /// The new folder, on a disk that can have a name for a folder with
    /// another name too, when the folders are made as they are named.
    pub(super) disk: Option<&'a Dir>,
    /// The output of an earlier entry that the arriving one replaces. It is
    /// on the disk until the new entry has a name, and has its name no more.
    pub(super) leaves: Option<&'a str>,
    pub(super) check: &'a dyn Fn() -> Result<(), ArchiveError>,
}

impl Naming<'_> {
    fn charge(&mut self, bytes: usize) -> Result<(), ArchiveError> {
        charge_plan(self.plan_bytes, bytes, self.limits)
    }

    /// Whether the disk has something at `written`, which has no output.
    fn on_disk(&self, written: &str) -> bool {
        let leaves = |path| self.rules.key(path) == self.rules.key(written);
        let second = |disk: &Dir| {
            can_be_second(split_path(written).1)
                && !self.leaves.is_some_and(leaves)
                && disk.symlink_metadata(native(written)).is_ok()
        };
        self.disk.is_some_and(second)
    }

    /// Whether the disk has a name of a folder in `path` that has no output.
    fn has_folder_of<N>(
        &self,
        nodes: &BTreeMap<String, N>,
        (path, directory): (&str, bool),
    ) -> bool {
        self.disk.is_some()
            && (path.match_indices('/').map(|(end, _)| end))
                .chain(directory.then_some(path.len()))
                .map(|end| &path[..end])
                .any(|folder| !nodes.contains_key(&self.rules.key(folder)) && self.on_disk(folder))
    }
}

/// A folder of the archive whose contents go into another one, because the
/// destination takes the two for one folder.
struct Merged {
    written: String,
    entry: Option<EntryId>,
}

/// The names that are not the archive's. The outputs with their paths are in
/// the nodes that each function gets.
#[derive(Default)]
pub(super) struct InOrder {
    /// The paths of the folders and files whose last name is another one, by
    /// their path in the archive. An entry that replaces an earlier one gets
    /// its name again.
    folders: HashMap<String, String>,
    files: HashMap<String, String>,
    merged: HashMap<String, Merged>,
    /// The names kept for items whose `._` file came first, by the item's
    /// path in the archive, and the items by the keys of these names.
    kept: HashMap<String, String>,
    kept_keys: HashMap<String, String>,
    numbers: Numbers,
}

/// The path in the archive of what `node` is.
fn archive_path(node: &PathNode) -> &str {
    node.archived
        .as_ref()
        .map_or(&node.spelling, |archived| &archived.path)
}

impl InOrder {
    /// Whether every output has its name from the archive so far.
    fn is_plain(&self) -> bool {
        self.folders.is_empty()
            && self.files.is_empty()
            && self.merged.is_empty()
            && self.kept.is_empty()
    }

    /// Where the folder or file at `path` in the archive is written, as far
    /// as the names given so far say.
    pub(super) fn written<'p>(&'p self, path: &'p str, directory: bool) -> Cow<'p, str> {
        if self.is_plain() {
            return Cow::Borrowed(path);
        }
        if !directory && let Some(written) = self.files.get(path) {
            return Cow::Borrowed(written);
        }
        let folder = |end: usize| {
            let folder = &path[..end];
            let merged = || self.merged.get(folder).map(|merged| &merged.written);
            self.folders.get(folder).or_else(merged)
        };
        if directory && let Some(written) = folder(path.len()) {
            return Cow::Borrowed(written);
        }
        path.rmatch_indices('/')
            .find_map(|(end, _)| Some(format!("{}{}", folder(end)?, &path[end..])))
            .map_or(Cow::Borrowed(path), Cow::Owned)
    }

    /// Where the item at `path` in the archive is written, when a link that
    /// names this path does not lead there. A path that two entries want is
    /// that of the one that has it, but only a folder has something in it.
    pub(super) fn elsewhere<N: AsRef<PathNode>>(
        &self,
        nodes: &BTreeMap<String, N>,
        rules: NameRules,
        path: &str,
    ) -> Option<String> {
        if self.is_plain() {
            return None;
        }
        let there = |path: &str| {
            let node = nodes.get(&rules.key(path)).map(AsRef::as_ref);
            node.is_some_and(|node| node.spelling == path)
        };
        let itself = [false, true]
            .into_iter()
            .map(|directory| self.written(path, directory).into_owned())
            .find(|written| written != path && !there(path) && there(written));
        let inside = || {
            let (parent, _) = path.rsplit_once('/')?;
            let written = self.written(parent, true);
            Some(format!("{written}{}", &path[parent.len()..]))
        };
        itself
            .or_else(inside)
            .filter(|written| rules.key(written) != rules.key(path))
    }

    /// The key of the folder or the file that is the output of `path`.
    fn find<N: AsRef<PathNode>>(
        &self,
        nodes: &BTreeMap<String, N>,
        rules: NameRules,
        path: &str,
        directory: bool,
    ) -> Option<String> {
        let written = self.written(path, directory);
        let key = rules.key(&written);
        let node = nodes.get(&key)?.as_ref();
        let merged = || self.merged.get(path).is_some_and(|_| directory);
        (node.directory == directory
            && node.spelling == *written
            && (archive_path(node) == path || merged()))
        .then_some(key)
    }

    /// The key of the output that the latest entry with the path `path` in
    /// the archive has, or of the folder that is there for its contents.
    pub(super) fn output_of<N: AsRef<PathNode>>(
        &self,
        nodes: &BTreeMap<String, N>,
        rules: NameRules,
        path: &str,
    ) -> Option<String> {
        if self.is_plain() {
            let key = rules.key(path);
            let node = nodes.get(&key)?.as_ref();
            return (node.spelling == path).then_some(key);
        }
        self.entry_of(nodes, rules, path)
            .or_else(|| self.find(nodes, rules, path, true))
    }

    /// The key of the output of an entry with the path `path`.
    pub(super) fn entry_of<N: AsRef<PathNode>>(
        &self,
        nodes: &BTreeMap<String, N>,
        rules: NameRules,
        path: &str,
    ) -> Option<String> {
        if self.is_plain() {
            let key = rules.key(path);
            let node = nodes.get(&key)?.as_ref();
            return (node.explicit && node.spelling == path).then_some(key);
        }
        [false, true].into_iter().find_map(|directory| {
            let key = self.find(nodes, rules, path, directory)?;
            let node = nodes[&key].as_ref();
            // The record of a merged folder can be that of either path.
            let its_own = match self.merged.get(path) {
                Some(merged) if directory => merged.entry == Some(node.owner),
                _ => !node.merged_owner,
            };
            (node.explicit && its_own).then_some(key)
        })
    }

    /// Give the entry `arrival` a path in `nodes`, and the folders above it
    /// that have none yet. What an earlier entry with its path left there was
    /// taken out before.
    pub(super) fn place<N>(
        &mut self,
        nodes: &mut BTreeMap<String, N>,
        arrival: Arrival<'_>,
        naming: &mut Naming<'_>,
    ) -> Result<Placed, ArchiveError>
    where
        N: AsRef<PathNode> + AsMut<PathNode> + From<PathNode>,
    {
        let Arrival {
            id,
            path,
            directory,
            companion,
        } = arrival;
        let rules = naming.rules;
        let described = apple_double_describes(path).filter(|_| companion);
        let follows = described
            .as_ref()
            .is_some_and(|(_, item)| rules.problem(split_path(item).1).is_some());
        if self.is_plain()
            && !follows
            && rules.check(id, path, naming.limits).is_ok()
            && !naming.has_folder_of(nodes, (path, directory))
        {
            let added = add_output(
                nodes,
                (path, directory, id),
                rules,
                naming.limits,
                naming.plan_bytes,
                naming.check,
            );
            match added {
                Err(ArchiveError::PathCollision { .. }) => {}
                added => {
                    return added.map(|()| Placed {
                        path: path.to_owned(),
                        again: false,
                    });
                }
            }
        }
        let mut parent = String::new();
        for (end, _) in path.match_indices('/') {
            parent = self.folder(nodes, (&path[..end], &parent), id, naming)?;
        }
        let (written, again) = if directory {
            let written = self.folder(nodes, (path, &parent), id, naming)?;
            let again = self.record(nodes, rules, (path, &written), id);
            (written, again)
        } else {
            let wanted = match described {
                Some((layout, item)) => {
                    self.beside(nodes, (path, &parent), (layout, &item), naming)?
                }
                None => None,
            };
            let written = self.add(nodes, (path, &parent), (false, id), wanted, naming)?;
            (written, false)
        };
        // A number or another character makes a path longer.
        if written.len() > naming.limits.max_path_bytes {
            return Err(ArchiveError::UnsafeEntryPath {
                entry_id: id,
                reason: "empty path or path exceeds the extraction length limit".into(),
            });
        }
        Ok(Placed {
            path: written,
            again,
        })
    }

    /// The folder `written` has the entry `id`, which is at `path` in the
    /// archive. Returns whether another entry has its record already.
    fn record<N: AsMut<PathNode>>(
        &mut self,
        nodes: &mut BTreeMap<String, N>,
        rules: NameRules,
        (path, written): (&str, &str),
        id: EntryId,
    ) -> bool {
        let merged = self.merged.get_mut(path);
        let merged_owner = merged.is_some();
        if let Some(merged) = merged {
            merged.entry = Some(id);
        }
        let Some(node) = nodes.get_mut(&rules.key(written)) else {
            return false;
        };
        let node = node.as_mut();
        if node.explicit {
            return true;
        }
        node.explicit = true;
        node.owner = id;
        node.merged_owner = merged_owner;
        false
    }

    /// The path of the folder at `path` in the archive, in the folder
    /// `parent` of the destination.
    fn folder<N>(
        &mut self,
        nodes: &mut BTreeMap<String, N>,
        (path, parent): (&str, &str),
        id: EntryId,
        naming: &mut Naming<'_>,
    ) -> Result<String, ArchiveError>
    where
        N: AsRef<PathNode> + AsMut<PathNode> + From<PathNode>,
    {
        (naming.check)()?;
        if let Some(key) = self.find(nodes, naming.rules, path, true) {
            return Ok(nodes[&key].as_ref().spelling.clone());
        }
        self.add(nodes, (path, parent), (true, id), None, naming)
    }

    /// The name to look for a `._` file at `path`, whose item is at `item` in
    /// the archive: the one that goes with the item's name. When the item
    /// comes later, its name is chosen now and kept for it.
    fn beside<N: AsRef<PathNode>>(
        &mut self,
        nodes: &BTreeMap<String, N>,
        (path, parent): (&str, &str),
        (layout, item): (AppleDoubleLayout, &str),
        naming: &mut Naming<'_>,
    ) -> Result<Option<String>, ArchiveError> {
        let rules = naming.rules;
        let last = split_path(item).1;
        if last.is_empty() {
            return Ok(None);
        }
        if let Some(key) = self.output_of(nodes, rules, item) {
            let name = split_path(&nodes[&key].as_ref().spelling).1;
            return Ok((name != last).then(|| format!("._{name}")));
        }
        if let Some(name) = self.kept.get(item) {
            return Ok(Some(format!("._{name}")));
        }
        if layout != AppleDoubleLayout::Beside {
            return Ok(None);
        }
        let fitted = rules.fitted(&format!("._{}", rules.fitted(last)));
        let both = |names: &Self, name: &str| {
            names.is_free(nodes, rules, &join(parent, name), path)
                && names.is_free(nodes, rules, &join(parent, &name[2..]), item)
        };
        let name = if both(self, &fitted) {
            fitted
        } else {
            let start = join(parent, &fitted);
            let mut numbers = std::mem::take(&mut self.numbers);
            let numbered = numbers.next(rules, (&start, parent), false, |candidate| {
                (naming.check)()?;
                Ok(both(self, split_path(candidate).1))
            });
            self.numbers = numbers;
            let numbered = numbered?;
            naming.charge(Numbers::size(&numbered))?;
            split_path(&numbered).1.to_owned()
        };
        let kept = &name[2..];
        if kept == last {
            return Ok(None);
        }
        let key = rules.key(&join(parent, kept));
        naming.charge(2 * item.len() + kept.len() + key.len())?;
        self.kept.insert(item.to_owned(), kept.to_owned());
        self.kept_keys.insert(key, item.to_owned());
        Ok(Some(name))
    }

    /// Whether nothing has the name `written`, and none is kept for another
    /// item than `path`.
    fn is_free<N>(
        &self,
        nodes: &BTreeMap<String, N>,
        rules: NameRules,
        written: &str,
        path: &str,
    ) -> bool {
        let key = rules.key(written);
        !nodes.contains_key(&key) && self.kept_keys.get(&key).is_none_or(|item| item == path)
    }

    /// Add the output of `path` to the folder `parent` of the destination,
    /// under its own name, `wanted` or another one. A folder that the
    /// destination takes for one that is there goes into that one.
    fn add<N>(
        &mut self,
        nodes: &mut BTreeMap<String, N>,
        (path, parent): (&str, &str),
        (directory, id): (bool, EntryId),
        wanted: Option<String>,
        naming: &mut Naming<'_>,
    ) -> Result<String, ArchiveError>
    where
        N: AsRef<PathNode> + From<PathNode>,
    {
        let rules = naming.rules;
        let raw = split_path(path).1;
        let problem = rules.problem(raw);
        let fitted = match (&wanted, problem) {
            (Some(wanted), _) => rules.fitted(wanted),
            (None, Some(_)) => rules.fitted(raw),
            (None, None) => raw.to_owned(),
        };
        let first = join(parent, &fitted);
        if directory
            && let Some(node) = nodes.get(&rules.key(&first)).map(AsRef::as_ref)
            && node.directory
            && rules.key(split_path(archive_path(node)).1) == rules.key(raw)
        {
            let written = node.spelling.clone();
            naming.charge(path.len() + written.len())?;
            self.folders.remove(path);
            self.merged.insert(
                path.to_owned(),
                Merged {
                    written: written.clone(),
                    entry: None,
                },
            );
            return Ok(written);
        }
        // The name that its `._` file has, or that an earlier entry with this
        // path had.
        let kept = self.kept.remove(path).map(|name| {
            let written = join(parent, &name);
            self.kept_keys.remove(&rules.key(&written));
            written
        });
        let given = if directory {
            &self.folders
        } else {
            &self.files
        };
        let before = given
            .get(path)
            .filter(|written| split_path(written).0 == parent)
            .cloned();
        let written = match kept
            .into_iter()
            .chain(before)
            .chain([first.clone()])
            .find(|written| {
                self.is_free(nodes, rules, written, path) && !(directory && naming.on_disk(written))
            }) {
            Some(written) => written,
            None => {
                let mut numbers = std::mem::take(&mut self.numbers);
                let numbered = numbers.next(rules, (&first, parent), directory, |candidate| {
                    (naming.check)()?;
                    Ok(self.is_free(nodes, rules, candidate, path))
                });
                self.numbers = numbers;
                let numbered = numbered?;
                naming.charge(Numbers::size(&numbered))?;
                numbered
            }
        };
        let name = split_path(&written).1;
        let problem = (name != raw).then(|| {
            if wanted.is_some() {
                NameProblem::GoesWith
            } else {
                problem.unwrap_or(NameProblem::Taken)
            }
        });
        let given = if directory {
            &mut self.folders
        } else {
            &mut self.files
        };
        if problem.is_some() {
            charge_plan(naming.plan_bytes, path.len() + written.len(), naming.limits)?;
            given.insert(path.to_owned(), written.clone());
        } else {
            given.remove(path);
        }
        if directory {
            self.merged.remove(path);
        }
        if nodes.len() >= naming.limits.max_output_paths {
            return Err(ArchiveError::LimitExceeded("output path count".into()));
        }
        let key = rules.key(&written);
        naming.charge(key.len() + path.len() + written.len())?;
        nodes.insert(
            key,
            N::from(PathNode {
                spelling: written.clone(),
                directory,
                owner: id,
                explicit: !directory,
                archived: (written != path).then(|| {
                    Box::new(ArchivePath {
                        path: path.to_owned(),
                        problem,
                    })
                }),
                merged_owner: false,
            }),
        );
        Ok(written)
    }

    /// Give the output with the key `key` the next number, because the
    /// destination has something with its name that this extraction did not
    /// write there or does not know.
    pub(super) fn renumber<N>(
        &mut self,
        nodes: &mut BTreeMap<String, N>,
        key: &str,
        naming: &mut Naming<'_>,
    ) -> Result<String, ArchiveError>
    where
        N: AsRef<PathNode> + AsMut<PathNode>,
    {
        let rules = naming.rules;
        let Some(mut node) = nodes.remove(key) else {
            return Err(ArchiveError::DestinationChanged);
        };
        let (path, taken) = {
            let node = node.as_ref();
            (archive_path(node).to_owned(), node.spelling.clone())
        };
        let mut numbers = std::mem::take(&mut self.numbers);
        let parent = split_path(&taken).0;
        let numbered = numbers.next(rules, (&taken, parent), false, |candidate| {
            Ok(self.is_free(nodes, rules, candidate, &path) && rules.key(candidate) != key)
        });
        self.numbers = numbers;
        let written = numbered?;
        naming.charge(Numbers::size(&written) + 2 * (path.len() + written.len()))?;
        self.files.insert(path.clone(), written.clone());
        let inner = node.as_mut();
        let problem = inner
            .archived
            .as_ref()
            .and_then(|archived| archived.problem)
            .unwrap_or(NameProblem::Taken);
        inner.spelling.clone_from(&written);
        inner.archived = Some(Box::new(ArchivePath {
            path,
            problem: Some(problem),
        }));
        nodes.insert(rules.key(&written), node);
        Ok(written)
    }

    pub(super) fn into_numbers(self) -> Numbers {
        self.numbers
    }

    /// The outputs in `nodes` whose names are not the archive's.
    pub(super) fn changed<'n>(
        &self,
        nodes: impl Iterator<Item = &'n PathNode>,
    ) -> Vec<ChangedName> {
        let mut merged: HashMap<&str, Vec<(&str, Option<EntryId>)>> = HashMap::new();
        for (path, folder) in &self.merged {
            merged
                .entry(&folder.written)
                .or_default()
                .push((path, folder.entry));
        }
        let mut changed = Vec::new();
        for node in nodes {
            if let Some(archived) = &node.archived
                && let Some(problem) = archived.problem
            {
                changed.push(ChangedName {
                    entry_id: (node.explicit && !node.merged_owner).then_some(node.owner),
                    path: archived.path.clone(),
                    written: node.spelling.clone(),
                    directory: node.directory,
                    problem,
                });
            }
            if node.directory
                && let Some(paths) = merged.remove(&*node.spelling)
            {
                changed.extend(paths.into_iter().map(|(path, entry_id)| ChangedName {
                    entry_id,
                    path: path.to_owned(),
                    written: node.spelling.clone(),
                    directory: true,
                    problem: NameProblem::SameFolder,
                }));
            }
        }
        // Parents before what is in them, and otherwise as the paths sort.
        changed.sort_by(|left, right| left.path.split('/').cmp(right.path.split('/')));
        changed
    }
}

/// Take what an earlier entry with the path `path` has out of `nodes`, as an
/// extraction does when the later one arrives. A folder that holds something,
/// or that the later entry is too, stays.
pub(super) fn detach(
    names: &InOrder,
    nodes: &mut BTreeMap<String, PathNode>,
    rules: NameRules,
    (path, directory): (&str, bool),
) {
    let Some(key) = names.entry_of(nodes, rules, path) else {
        return;
    };
    let prefix = format!("{key}/");
    let holds = nodes
        .range(prefix.clone()..)
        .next()
        .is_some_and(|(child, _)| child.starts_with(&prefix));
    match nodes.get_mut(&key) {
        Some(node) if node.directory && (holds || directory) => {
            node.explicit = false;
            node.merged_owner = false;
        }
        _ => {
            nodes.remove(&key);
        }
    }
}
