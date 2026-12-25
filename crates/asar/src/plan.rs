//! What a change makes of the list and of the data.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::ops::ControlFlow;

use crate::archive::{Archive, EMPTY};
use crate::entry::{Entry, Kind};
use crate::error::{Error, Limit, NameProblem, Result, check_name, invalid};
use crate::header::{Header, Limits, head};
use crate::list::{self, MAX_PATH, path_too_long};
use crate::progress::{Count, Phase, Progress, unwatched};
use crate::tree::{TOP, Tree, quoted};
use crate::write::{BLOCK, integrity};

/// More folders in each other than [`crate::list::parse`] reads.
const MAX_DEPTH: usize = 128;

/// What to change in an archive.
///
/// `T` is what finds the contents of a new file when it is written, such as a
/// path or the bytes themselves. Indexes are those of the archive that the
/// changes are for. Paths have `/` between the names, and folders that are
/// not there yet are made. A path with an empty name in it, such as `/a` or
/// `a//b`, is refused. Only the path of a folder can have one `/` at its end.
///
/// An entry can get a new path and new contents together. A second path or
/// second contents for one entry are refused, and so are both for an entry
/// that is removed.
///
/// Nothing is checked here. [`Archive::plan`] does that.
#[derive(Clone, Debug)]
pub struct Changes<T> {
    removed: Vec<usize>,
    renamed: Vec<(usize, String)>,
    replaced: Vec<(usize, u64, T)>,
    added: Vec<Added<T>>,
}

#[derive(Clone, Debug)]
enum Added<T> {
    Folder(String),
    File {
        path: String,
        size: u64,
        executable: bool,
        contents: T,
    },
}

impl<T> Default for Changes<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Changes<T> {
    pub fn new() -> Self {
        Self {
            removed: Vec::new(),
            renamed: Vec::new(),
            replaced: Vec::new(),
            added: Vec::new(),
        }
    }

    /// Take an entry out. For a folder, [`Archive::below`] gives what else
    /// has to go. The change is refused when something stays in it that is
    /// not moved out. What the list has below a link goes with the link.
    pub fn remove(&mut self, index: usize) -> &mut Self {
        self.removed.push(index);
        self
    }

    /// Give an entry another path, which can be in another folder. What a
    /// folder has in it goes with it. Links keep their targets.
    pub fn rename(&mut self, index: usize, path: impl Into<String>) -> &mut Self {
        self.renamed.push((index, path.into()));
        self
    }

    /// Give a file new contents of `size` bytes. It keeps its place in the
    /// list and its mark as executable.
    pub fn replace(&mut self, index: usize, size: u64, contents: T) -> &mut Self {
        self.replaced.push((index, size, contents));
        self
    }

    /// Add a file of `size` bytes at the end of its folder. Electron finds no
    /// file larger than [`ELECTRON_MAX_SIZE`](crate::ELECTRON_MAX_SIZE).
    pub fn add_file(
        &mut self,
        path: impl Into<String>,
        size: u64,
        executable: bool,
        contents: T,
    ) -> &mut Self {
        self.added.push(Added::File {
            path: path.into(),
            size,
            executable,
            contents,
        });
        self
    }

    /// Make a folder. One that is there already stays as it is.
    pub fn add_folder(&mut self, path: impl Into<String>) -> &mut Self {
        self.added.push(Added::Folder(path.into()));
        self
    }
}

/// A file that gets its contents from the caller.
#[derive(Debug)]
pub(crate) struct NewFile<T> {
    pub item: usize,
    pub size: u64,
    pub executable: bool,
    pub contents: T,
}

/// A checked change that has written nothing yet. [`Archive::plan`] makes one.
#[derive(Debug)]
pub struct Plan<'a, T, R> {
    pub(crate) archive: &'a Archive,
    pub(crate) source: R,
    pub(crate) tree: Tree,
    pub(crate) kept: Kept,
    /// The files with new contents, in the order of their data.
    pub(crate) new: Vec<NewFile<T>>,
    /// Where each kept file ends in the new data, in order.
    pub(crate) ends: Vec<u64>,
    /// The length of the list and of what comes before it.
    pub(crate) head: u64,
    length: u64,
    entries: Vec<Entry>,
    renamed: usize,
}

impl<T, R> Plan<'_, T, R> {
    /// The length that the new archive will have.
    #[expect(clippy::len_without_is_empty, reason = "an archive is never empty")]
    pub fn len(&self) -> u64 {
        self.length
    }

    /// What the new archive will have in it. The checksums of new files are
    /// not known yet and are zeros.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// How many entries get another name or folder.
    pub fn renamed(&self) -> usize {
        self.renamed
    }
}

impl Archive {
    /// Check changes, and work out the new list and which data stays.
    /// Nothing is written.
    ///
    /// `source` is what the archive was opened from, or another handle to the
    /// same file. The list is read from it again and has to be the same. The
    /// new archive takes its data from it later.
    ///
    /// What is not changed stays as it is: the order of the list, fields that
    /// this crate does not know, and data that files share. New data comes
    /// after the old. Data that no file has any more is left out, but data
    /// that no file had before stays.
    pub fn plan<T, R: Read + Seek>(
        &self,
        changes: Changes<T>,
        source: R,
    ) -> Result<Plan<'_, T, R>> {
        self.plan_with_progress(changes, source, unwatched)
    }

    /// The same with a callback that can stop it.
    pub fn plan_with_progress<T, R: Read + Seek>(
        &self,
        changes: Changes<T>,
        mut source: R,
        mut progress: impl FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<Plan<'_, T, R>> {
        if let Some(reason) = self.read_only() {
            return Err(Error::ReadOnly(reason));
        }
        let mut count = Count::new(&mut progress, Phase::Planning, self.entries.len() as u64);
        count.report()?;
        let json = self.list_text(&mut source)?;
        let tree = Tree::read(json, &mut count)?;
        if tree.len() != self.entries.len() + 1 {
            return Err(invalid(
                "its list was split in another way than it was read",
            ));
        }
        Editing::new(self, tree).apply(changes, source, &mut count)
    }

    /// The list as it is in the file, checked to be the one that was read.
    fn list_text(&self, source: &mut (impl Read + Seek)) -> Result<String> {
        if self.is_new() {
            return Ok(EMPTY.into());
        }
        let header = Header::read(source, &Limits::none()).map_err(|error| match error {
            Error::Invalid(_) => Error::Changed,
            error => error,
        })?;
        let same = header.length == self.length()
            && header.data_start == self.data_start()
            && header.sha256() == self.header_sha256();
        if !same {
            return Err(Error::Changed);
        }
        String::from_utf8(header.into_json()).map_err(|_| Error::Changed)
    }

    /// Fail when a change of the entry would need one beside the archive.
    fn check_inside(&self, index: usize) -> Result<()> {
        let entry = self.entry(index)?;
        if self.holds_unpacked(index) {
            return Err(Error::Unpacked {
                path: self.path(index).unwrap_or_default(),
                is_folder: entry.kind == Kind::Folder,
            });
        }
        Ok(())
    }
}

/// A name that can be written.
fn stored_name(name: &str) -> Result<&str> {
    match check_name(name) {
        Err(problem) => Err(Error::Name {
            name: name.to_owned(),
            problem,
        }),
        Ok(()) => Ok(name),
    }
}

/// `path`, when no name in it is empty.
fn checked_path(path: &str) -> Result<&str> {
    if path.split('/').any(str::is_empty) {
        return Err(Error::Name {
            name: String::new(),
            problem: NameProblem::Empty,
        });
    }
    Ok(path)
}

/// The same for a folder, whose path can end with a slash.
fn folder_path(path: &str) -> Result<&str> {
    checked_path(path.strip_suffix('/').unwrap_or(path))
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

fn unreadable(error: Error) -> Error {
    match error {
        Error::Invalid(_) => Error::Unreadable(error.to_string()),
        error => error,
    }
}

/// The tree while the changes are put in it.
struct Editing<'a> {
    archive: &'a Archive,
    tree: Tree,
    /// The folders by their new path.
    folders: HashMap<String, usize>,
    /// The folders that got an item or a new name in them.
    touched: Vec<usize>,
}

impl<'a> Editing<'a> {
    fn new(archive: &'a Archive, tree: Tree) -> Self {
        Self {
            archive,
            tree,
            folders: HashMap::new(),
            touched: Vec::new(),
        }
    }

    fn apply<T, R>(
        mut self,
        changes: Changes<T>,
        source: R,
        count: &mut Count<'_, '_>,
    ) -> Result<Plan<'a, T, R>> {
        let archive = self.archive;
        let old_items = self.tree.len();
        let mut gone = vec![false; old_items];
        for &index in &changes.removed {
            archive.check_inside(index)?;
            gone[index + 1] = true;
        }
        // Two wishes for one entry that do not go together.
        let clash = |index: usize, what: &str| {
            let path = archive.path(index).unwrap_or_default();
            Err(Error::Refused(format!("“{path}” cannot be {what}")))
        };
        let mut names = HashMap::new();
        for (index, path) in &changes.renamed {
            archive.check_inside(*index)?;
            let path = if archive.entries[*index].kind == Kind::Folder {
                folder_path(path)?
            } else {
                checked_path(path)?
            };
            if gone[index + 1] {
                return clash(*index, "both renamed and removed");
            }
            if names.insert(index + 1, path).is_some() {
                return clash(*index, "renamed twice");
            }
        }
        let renamed = self.place(&names, &gone, count)?;

        let mut new = Vec::new();
        let mut replaced = vec![false; old_items];
        for (index, size, contents) in changes.replaced {
            archive.check_inside(index)?;
            let entry = &archive.entries[index];
            let item = index + 1;
            let Kind::File(file) = &entry.kind else {
                return clash(index, "replaced by a file");
            };
            if gone[item] {
                return clash(index, "both replaced and removed");
            }
            if replaced[item] {
                return clash(index, "replaced twice");
            }
            replaced[item] = true;
            new.push(NewFile {
                item,
                size,
                executable: file.executable,
                contents,
            });
        }
        for added in changes.added {
            count.report()?;
            match added {
                Added::Folder(path) => {
                    self.folder(folder_path(&path)?)?;
                }
                Added::File {
                    path,
                    size,
                    executable,
                    contents,
                } => {
                    let path = checked_path(&path)?;
                    let (parent, leaf) = path.rsplit_once('/').unwrap_or(("", path));
                    let folder = self.folder(parent)?;
                    self.enter(folder)?;
                    let item = self.tree.add_file(folder, stored_name(leaf)?);
                    new.push(NewFile {
                        item,
                        size,
                        executable,
                        contents,
                    });
                }
            }
        }
        self.check_names()?;
        let mut tree = self.tree;
        let listed = tree.walk().len();
        if listed + gone.iter().filter(|gone| **gone).count() + 1 != tree.len() {
            return Err(Error::Refused(
                "a folder cannot be moved into itself".into(),
            ));
        }

        let stays = |index: usize| !gone[index + 1] && !replaced[index + 1];
        // What is below a link goes where the link goes.
        let files = files_inside(archive)
            .map(|(index, file, offset)| (offset, file.size, stays(index)))
            .chain(
                tree.hidden()
                    .iter()
                    .map(|file| (file.offset, file.size, !gone[file.link])),
            );
        let kept = kept(archive.length() - archive.data_start(), files);
        let mut ends = Vec::new();
        for (index, file, offset) in files_inside(archive) {
            if stays(index) {
                let place = kept.place(offset);
                ends.push(place + file.size);
                if place != offset {
                    tree.set(index + 1, "offset", &quoted(&place.to_string()));
                }
            }
        }
        ends.sort_unstable();
        for index in 0..tree.hidden().len() {
            let file = &tree.hidden()[index];
            let place = kept.place(file.offset);
            if place != file.offset {
                tree.move_hidden(index, place);
            }
        }
        let too_long = |limit| move || Error::Limit(limit);
        let mut at = kept.length;
        for file in &new {
            tree.set(file.item, "size", &file.size.to_string());
            tree.set(file.item, "offset", &quoted(&at.to_string()));
            if file.item >= old_items && file.executable {
                tree.set(file.item, "executable", "true");
            }
            // The list is as long with the real checksums as with these.
            let blocks = file.size.div_ceil(BLOCK).max(1);
            if blocks * 67 > u64::from(u32::MAX) {
                return Err(Error::Limit(Limit::ListBytes));
            }
            let zeros = vec![[0; 32]; blocks as usize];
            tree.set(file.item, "integrity", &integrity(&[0; 32], &zeros));
            at = at
                .checked_add(file.size)
                .ok_or_else(too_long(Limit::DataBytes))?;
        }
        let json = tree.write();
        // Too many folders in each other, or a path that is too long, shows
        // before anything is written.
        let entries = list::parse(json.as_bytes(), &Limits::none(), count)
            .map_err(unreadable)?
            .entries;
        let head = head(&json)?.len() as u64;
        Ok(Plan {
            archive,
            source,
            tree,
            kept,
            new,
            ends,
            head,
            length: head
                .checked_add(at)
                .ok_or_else(too_long(Limit::DataBytes))?,
            entries,
            renamed,
        })
    }

    /// The entry of an item that the archive had before.
    fn entry(&self, item: usize) -> Option<&Entry> {
        self.archive.entries.get(item.checked_sub(1)?)
    }

    /// Put the kept entries where their new names say. `names` has the new
    /// path of an item. Returns how many got another name or folder.
    fn place(
        &mut self,
        names: &HashMap<usize, &str>,
        gone: &[bool],
        progress: &mut Count<'_, '_>,
    ) -> Result<usize> {
        let count = self.tree.len();
        // What a folder holds goes with it unless it has a path of its own.
        let mut paths = vec![String::new(); count];
        for item in 1..count {
            if item % 1024 == 0 {
                progress.report()?;
            }
            let entry = &self.archive.entries[item - 1];
            paths[item] = names.get(&item).map_or_else(
                || join(&paths[self.tree.parent(item)], &entry.name),
                |&path| path.to_owned(),
            );
            if !gone[item] && entry.kind == Kind::Folder {
                self.folders.entry(paths[item].clone()).or_insert(item);
            }
        }
        let mut out = gone.to_vec();
        let mut moves = Vec::new();
        let mut changed = 0;
        for item in 1..count {
            let Some(path) = names.get(&item) else {
                continue;
            };
            let (parent, leaf) = path.rsplit_once('/').unwrap_or(("", path));
            let old = self.tree.parent(item);
            let moved = gone[old] || paths[old] != parent;
            let renamed = *self.archive.entries[item - 1].name != *leaf;
            if renamed {
                self.tree.rename(item, stored_name(leaf)?);
                self.touched.push(old);
            }
            if moved {
                out[item] = true;
                moves.push((item, parent));
            }
            changed += usize::from(renamed || moved);
        }
        self.tree.detach(&out);
        for item in (1..count).filter(|&item| gone[item]) {
            if let Some(&left) = self.tree.items(item).first() {
                return Err(Error::Refused(format!(
                    "“{}” cannot be deleted without “{}”, which is in it",
                    paths[item], paths[left]
                )));
            }
        }
        for (item, parent) in moves {
            let folder = self.folder(parent)?;
            self.enter(folder)?;
            self.tree.attach(item, folder);
        }
        Ok(changed)
    }

    /// Fail when the files of a folder belong beside the archive.
    fn enter(&mut self, folder: usize) -> Result<()> {
        let mut at = folder;
        while at != TOP {
            if self.entry(at).is_some_and(|entry| entry.unpacked) {
                return Err(Error::IntoUnpacked {
                    folder: self.archive.path(at - 1).unwrap_or_default(),
                });
            }
            at = self.tree.parent(at);
        }
        self.touched.push(folder);
        Ok(())
    }

    /// The folder at `path`, made when nothing is there. No name in `path` is
    /// empty, and an empty path is the top.
    fn folder(&mut self, path: &str) -> Result<usize> {
        if path.len() > MAX_PATH {
            return Err(unreadable(path_too_long()));
        }
        if path.split('/').count() > MAX_DEPTH {
            return Err(unreadable(invalid("it has too many folders in each other")));
        }
        let mut folder = TOP;
        if path.is_empty() {
            return Ok(folder);
        }
        let mut at = 0;
        for name in path.split('/') {
            at += name.len() + usize::from(at > 0);
            folder = match self.folders.get(&path[..at]) {
                Some(&folder) => folder,
                None => {
                    self.enter(folder)?;
                    let made = self.tree.add_folder(folder, stored_name(name)?);
                    self.folders.insert(path[..at].to_owned(), made);
                    made
                }
            };
        }
        Ok(folder)
    }

    /// Fail when a folder that was changed has a name twice.
    fn check_names(&mut self) -> Result<()> {
        self.touched.sort_unstable();
        self.touched.dedup();
        for &folder in &self.touched {
            let mut names: Vec<_> = self
                .tree
                .items(folder)
                .iter()
                .map(|&item| self.tree.name(item))
                .collect();
            names.sort_unstable();
            if let Some(pair) = names.windows(2).find(|pair| pair[0] == pair[1]) {
                return Err(Error::Refused(format!(
                    "two items of one folder would have the name “{}”",
                    pair[0]
                )));
            }
        }
        Ok(())
    }
}

/// The files in the archive that have a place in its data, with that.
fn files_inside(archive: &Archive) -> impl Iterator<Item = (usize, &crate::entry::File, u64)> + '_ {
    archive
        .entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| match &entry.kind {
            Kind::File(file) => Some((index, file, file.offset?)),
            _ => None,
        })
}

/// Which of `length` bytes of data stay. `files` has the offset and the size
/// of each file, and whether the file stays.
fn kept(length: u64, files: impl Iterator<Item = (u64, u64, bool)>) -> Kept {
    let mut dead = Vec::new();
    let mut used = Vec::new();
    for (offset, size, stays) in files.filter(|&(_, size, _)| size > 0) {
        // An archive with a file that goes on past its end is read-only.
        let range = (offset, offset + size);
        if stays {
            used.push(range);
        } else {
            dead.push(range);
        }
    }
    Kept::new(length, dead, used)
}

type Range = (u64, u64);

/// `ranges` in order, with those that touch or overlap as one.
fn merged(mut ranges: Vec<Range>) -> Vec<Range> {
    ranges.sort_unstable();
    let mut merged: Vec<Range> = Vec::new();
    for (from, to) in ranges {
        match merged.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => merged.push((from, to)),
        }
    }
    merged
}

/// What of `ranges` is in none of `cuts`. Both are in order and apart.
fn without(ranges: &[Range], cuts: &[Range]) -> Vec<Range> {
    let mut left = Vec::new();
    let mut cuts = cuts.iter().peekable();
    for &(mut from, to) in ranges {
        while let Some(&&(cut, end)) = cuts.peek()
            && cut < to
        {
            if cut > from {
                left.push((from, cut));
            }
            from = from.max(end);
            if end > to {
                break;
            }
            cuts.next();
        }
        if from < to {
            left.push((from, to));
        }
    }
    left
}

/// The parts of the old data that the new archive has, one after another.
#[derive(Debug)]
pub(crate) struct Kept {
    /// Each part, and where it goes. Places are from the start of the data.
    pub parts: Vec<(Range, u64)>,
    pub length: u64,
}

impl Kept {
    /// Leave out what only the files in `gone` use. Data that no file has is
    /// kept, because nothing says what it is for.
    fn new(length: u64, gone: Vec<Range>, used: Vec<Range>) -> Self {
        let dead = without(&merged(gone), &merged(used));
        let mut at = 0;
        let parts = without(&[(0, length)], &dead)
            .into_iter()
            .map(|(from, to)| {
                let part = ((from, to), at);
                at += to - from;
                part
            })
            .collect();
        Self { parts, length: at }
    }

    /// Where the byte at `offset` of the old data is in the new data. An
    /// empty file can lie in a part that is left out.
    pub fn place(&self, offset: u64) -> u64 {
        let before = self.parts.partition_point(|((from, _), _)| *from <= offset);
        before.checked_sub(1).map_or(0, |index| {
            let ((from, to), at) = self.parts[index];
            at + offset.min(to) - from
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Kept;

    #[test]
    fn data_moves_together_when_a_part_is_left_out() {
        // Two files are gone, and a third shares the end of one of them.
        let kept = Kept::new(20, vec![(2, 6), (5, 9), (12, 14)], vec![(8, 12), (0, 2)]);
        assert_eq!(kept.parts, [((0, 2), 0), ((8, 12), 2), ((14, 20), 6)]);
        assert_eq!(kept.length, 12);
        for (old, new) in [
            (0, 0),
            (1, 1),
            (2, 2),
            (4, 2),
            (8, 2),
            (11, 5),
            (12, 6),
            (13, 6),
            (14, 6),
            (20, 12),
            (99, 12),
        ] {
            assert_eq!(kept.place(old), new, "{old}");
        }
        let nothing = Kept::new(5, vec![(0, 5)], Vec::new());
        assert_eq!((nothing.parts.len(), nothing.length), (0, 0));
        assert_eq!(nothing.place(3), 0);
    }
}
