//! The folder rows of a prepared document, without a count or size limit.
//!
//! A folder path is a prefix of a name the document already holds, so each
//! row keeps only where its path is found and how long it is. The rows then
//! take a fixed size each: their number is at most the number of slashes in
//! the names, and their memory grows with the listing, which the bytes read
//! while opening bound. Owned copies of every path would grow with the
//! square of a name's depth, which a small crafted archive can exploit.

use std::collections::BTreeMap;
use std::ops::Index;
use std::sync::Arc;

use arcforge_core::archive::{ArchiveError, ArchiveSnapshot, CancellationToken};

use super::jobs::check_cancel;

/// Where a folder path is found.
#[derive(Clone, Copy, Debug)]
enum Owner {
    /// The name of this entry of the document's snapshot.
    Entry(usize),
    /// A staged path the list keeps.
    Text(usize),
}

#[derive(Clone, Copy, Debug)]
struct FolderPath {
    owner: Owner,
    len: usize,
}

/// Every folder path of a document, sorted, each ending in a slash.
#[derive(Clone, Debug, Default)]
pub(super) struct FolderList {
    snapshot: Option<Arc<ArchiveSnapshot>>,
    texts: Vec<Arc<str>>,
    paths: Vec<FolderPath>,
}

impl FolderList {
    pub fn len(&self) -> usize {
        self.paths.len()
    }

    pub fn get(&self, index: usize) -> Option<&str> {
        self.paths.get(index).map(|path| self.resolve(*path))
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &str> + ExactSizeIterator {
        self.paths.iter().map(|path| self.resolve(*path))
    }

    /// The index of `path`, or where it would be inserted.
    pub fn binary_search(&self, path: &str) -> Result<usize, usize> {
        self.paths
            .binary_search_by(|candidate| self.resolve(*candidate).cmp(path))
    }

    fn resolve(&self, path: FolderPath) -> &str {
        let text = match path.owner {
            Owner::Entry(index) => self
                .snapshot
                .as_ref()
                .map_or("", |snapshot| snapshot.entries[index].name.display.as_str()),
            Owner::Text(index) => &self.texts[index],
        };
        &text[..path.len]
    }
}

impl Index<usize> for FolderList {
    type Output = str;

    fn index(&self, index: usize) -> &str {
        self.resolve(self.paths[index])
    }
}

impl<'a> IntoIterator for &'a FolderList {
    type Item = &'a str;
    type IntoIter = Box<dyn DoubleEndedIterator<Item = &'a str> + 'a>;

    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

/// Collects the folders of a document's names, then becomes its list.
pub(super) struct FolderListBuilder<'a> {
    snapshot: &'a Arc<ArchiveSnapshot>,
    texts: Vec<Arc<str>>,
    found: BTreeMap<&'a str, Owner>,
}

impl<'a> FolderListBuilder<'a> {
    pub fn new(snapshot: &'a Arc<ArchiveSnapshot>) -> Self {
        Self {
            snapshot,
            texts: Vec::new(),
            found: BTreeMap::new(),
        }
    }

    /// Add the folders that hold entry `index` of the snapshot.
    pub fn add_entry(
        &mut self,
        index: usize,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let snapshot: &'a ArchiveSnapshot = self.snapshot;
        let name = snapshot.entries[index].name.display.as_str();
        self.add(name, Owner::Entry(index), cancel)
    }

    /// Add the folders of a staged path, which may itself end in a slash.
    /// The list keeps its own copy of a path that holds a new folder.
    pub fn add_staged(
        &mut self,
        path: &'a str,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let Some(deepest) = path.rfind('/').filter(|&offset| offset > 0) else {
            return Ok(());
        };
        if self.found.contains_key(&path[..=deepest]) {
            return Ok(());
        }
        let index = self.texts.len();
        self.texts.push(Arc::from(path));
        self.add(path, Owner::Text(index), cancel)
    }

    /// Record every folder of `name` not yet found, deepest first: when a
    /// folder is already known, so are all that hold it, which keeps the
    /// work to one lookup per entry and one insertion per folder.
    fn add(
        &mut self,
        name: &'a str,
        owner: Owner,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        for (offset, _) in name.rmatch_indices('/') {
            if offset == 0 {
                break;
            }
            check_cancel(cancel)?;
            let folder = &name[..=offset];
            if self.found.contains_key(folder) {
                break;
            }
            self.found.insert(folder, owner);
        }
        Ok(())
    }

    pub fn finish(self) -> FolderList {
        let paths = self
            .found
            .into_iter()
            .map(|(folder, owner)| FolderPath {
                owner,
                len: folder.len(),
            })
            .collect();
        FolderList {
            snapshot: Some(Arc::clone(self.snapshot)),
            texts: self.texts,
            paths,
        }
    }
}
