//! Enter a member by its explicit address without changing its directory entry.
//! Real names win. Only a failed lookup ending in `!` may open an archive.
//! Enumeration, file reads and recursive copies never expand archives.

use std::path::PathBuf;
use std::sync::TryLockError;

use arcforge_core::archive::{OpenRequest, TraversalBudget, TraversalLimits, builtin_registry};

use super::{
    Arc, ArchiveError, ArchiveLimits, CacheLimits, CancellationToken, EntryId, EntryKind, Errno,
    File, FileAttr, FilenamePolicy, INodeNo, Mutex, OsStr, Path, RwLock, View, errno,
};

// Kernel lookups have neither a progress dialog nor a password channel. Bound
// the whole path, including any ancestors decoded on the way to the new view.
const DEPTH: u32 = 4;
const MAX_VIEWS: u64 = 8;
pub(super) const CHILD_CACHE: CacheLimits = CacheLimits {
    max_files: 16,
    max_bytes: 64 << 20,
};
// Lower bits are local item numbers. A slot never changes its meaning, even
// across a verified move. A different listing invalidates the entire mount.
const STRIDE: u64 = 1 << 40;

#[derive(Clone)]
struct Step {
    entry: EntryId,
    revision: String,
    interpretation: Option<String>,
}

struct Child {
    base: u64,
    source: INodeNo,
    parent: FileAttr,
    chain: Vec<Step>,
    view: View,
}

pub(super) struct Nested {
    path: PathBuf,
    children: RwLock<Vec<Arc<Child>>>,
    opening: Mutex<()>,
}

pub(super) struct Location<'a> {
    root: &'a View,
    child: Option<Arc<Child>>,
    local: INodeNo,
}

impl Location<'_> {
    pub(super) fn view(&self) -> &View {
        self.child.as_ref().map_or(self.root, |child| &child.view)
    }

    fn project(&self, mut attr: FileAttr) -> FileAttr {
        if let Some(child) = &self.child {
            attr.ino.0 += child.base;
        }
        attr
    }

    pub(super) fn attr(&self) -> Result<FileAttr, Errno> {
        self.view().attr(self.local).map(|a| self.project(a))
    }

    pub(super) fn link(&self) -> Result<String, Errno> {
        self.view().link(self.local).map(str::to_owned)
    }

    pub(super) fn open(&self, cancel: &CancellationToken) -> Result<File, Errno> {
        let mut file = self.view().open_file(self.local, cancel)?;
        if let Some(child) = &self.child {
            file.ino.0 += child.base;
        }
        Ok(file)
    }

    pub(super) fn list(
        &self,
        offset: u64,
        full: &mut impl FnMut(&FileAttr, u64, &str) -> bool,
    ) -> Result<(), Errno> {
        self.view().list(self.local, offset, |attr, cookie, name| {
            if self.local == INodeNo(1)
                && name == ".."
                && let Some(child) = &self.child
            {
                return full(&child.parent, cookie, name);
            }
            full(&self.project(*attr), cookie, name)
        })
    }
}

impl Nested {
    pub(super) fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            children: RwLock::default(),
            opening: Mutex::new(()),
        }
    }

    // The volume holds the write lock. No request can still own an Arc to
    // a child. Preserve its slot and cookies only after verifying the entire
    // chain again at the new path. Any failure retires the whole session.
    pub(super) fn follow(&mut self, path: &Path, cancel: &CancellationToken) -> Option<()> {
        self.path = path.to_owned();
        let mut children = std::mem::take(self.children.get_mut().ok()?);
        for child in &mut children {
            let child = Arc::get_mut(child)?;
            let (next, budget) = self.open(&child.chain, cancel).ok()?;
            if next.interpretation != child.view.interpretation
                || !next.index.same_listing(&child.view.index)
                || next.check_source().is_err()
            {
                return None;
            }
            budget.check().ok()?;
            child.view = next;
        }
        *self.children.get_mut().ok()? = children;
        Some(())
    }

    pub(super) fn at<'a>(&self, root: &'a View, ino: INodeNo) -> Result<Location<'a>, Errno> {
        let local = INodeNo(ino.0 % STRIDE);
        let base = ino.0 - local.0;
        let child = if base == 0 {
            None
        } else {
            root.check_source()?;
            Some(
                self.children
                    .read()
                    .map_err(|_| Errno::EIO)?
                    .iter()
                    .find(|c| c.base == base)
                    .cloned()
                    .ok_or(Errno::ENOENT)?,
            )
        };
        Ok(Location { root, child, local })
    }

    pub(super) fn lookup(
        &self,
        root: &View,
        parent: INodeNo,
        name: &OsStr,
        cancel: &CancellationToken,
    ) -> Result<FileAttr, Errno> {
        let here = self.at(root, parent)?;
        let view = here.view();
        match view.lookup_attr(here.local, name) {
            Ok(attr) => return Ok(here.project(attr)),
            Err(Errno::ENOENT) => {}
            Err(e) => return Err(e),
        }
        let name = name
            .to_str()
            .and_then(|n| n.strip_suffix('!'))
            .ok_or(Errno::ENOENT)?;
        let source = view.lookup(here.local, OsStr::new(name))?;
        let item = view.item(source)?;
        if item.kind != EntryKind::File || item.renamed || item.source != item.data_entry {
            return Err(Errno::ENOENT);
        }
        if item.encrypted {
            return Err(Errno::EACCES);
        }
        let entry = item.data_entry.ok_or(Errno::ENOTSUP)?;
        let source = here.project(view.indexed_attr(source)?).ino;
        if cancel.is_cancelled() {
            return Err(Errno::EINTR);
        }
        let existing = || -> Result<Option<FileAttr>, Errno> {
            let child = self
                .children
                .read()
                .map_err(|_| Errno::EIO)?
                .iter()
                .find(|c| c.source == source)
                .cloned();
            child
                .map(|child| {
                    Location {
                        root,
                        child: Some(child),
                        local: INodeNo(1),
                    }
                    .attr()
                })
                .transpose()
        };
        if let Some(attr) = existing()? {
            return Ok(attr);
        }
        // Keep all ordinary reads available while a worker decodes an entry.
        // Another new path can retry without waiting in an uninterruptible queue.
        let _opening = self.opening.try_lock().map_err(|e| match e {
            TryLockError::WouldBlock => Errno::EAGAIN,
            TryLockError::Poisoned(_) => Errno::EIO,
        })?;
        if let Some(attr) = existing()? {
            return Ok(attr);
        }
        let slot = self.children.read().map_err(|_| Errno::EIO)?.len() as u64;
        if slot >= MAX_VIEWS {
            return Err(Errno::ENOSPC);
        }
        let base = (slot + 1) * STRIDE;
        let mut chain = here
            .child
            .as_ref()
            .map_or_else(Vec::new, |child| child.chain.clone());
        chain.push(Step {
            entry,
            revision: view.index.revision().to_owned(),
            interpretation: view.interpretation.clone(),
        });
        let parent = here.attr()?;
        let (next, budget) = self.open(&chain, cancel).map_err(errno)?;
        root.check_source()?;
        let mut attr = next.attr(INodeNo(1))?;
        attr.ino.0 += base;
        let mut children = self.children.write().map_err(|_| Errno::EIO)?;
        budget.check().map_err(errno)?;
        children.push(Arc::new(Child {
            base,
            source,
            parent,
            chain,
            view: next,
        }));
        Ok(attr)
    }

    // The mounted index discarded editing metadata. Reopen through the
    // registry only on an explicit first visit. Use the same entry IDs,
    // revision and interpretation at each hop, never a path from the archive.
    fn open(
        &self,
        chain: &[Step],
        cancel: &CancellationToken,
    ) -> Result<(View, TraversalBudget), ArchiveError> {
        if chain.len() > DEPTH as usize {
            return Err(ArchiveError::LimitExceeded("nested folder depth".into()));
        }
        let limits = ArchiveLimits::default();
        let traversal = TraversalLimits {
            max_depth: DEPTH,
            max_read_bytes: limits.max_read_bytes,
            max_decoded_bytes: limits.max_read_bytes,
            max_metadata_bytes: limits.max_metadata_bytes,
            max_temp_bytes: CHILD_CACHE.max_bytes,
            time_limit: limits.operation_timeout,
            ..TraversalLimits::default()
        };
        let budget = TraversalBudget::new(traversal, cancel);
        let policy = FilenamePolicy::default();
        let request = OpenRequest::new(&policy, &limits, &budget);
        let registry = builtin_registry();
        let mut snapshot = registry.open_request(&self.path, &request)?;
        for step in chain {
            let interpretation = snapshot
                .location
                .as_ref()
                .and_then(|l| l.current())
                .map(|l| l.interpretation.id.as_str());
            if step.revision != snapshot.metadata_revision
                || step.interpretation.as_deref() != interpretation
            {
                return Err(ArchiveError::SourceChanged);
            }
            let entry = snapshot
                .entry(step.entry)
                .ok_or(ArchiveError::SourceChanged)?;
            if entry.encrypted || snapshot.names_encrypted() {
                return Err(ArchiveError::PasswordRequired {
                    entry_id: Some(step.entry),
                });
            }
            // The projected folder omits some entries, including links
            // without a verified target. Their names are still reserved.
            let address = format!("{}!", entry.name.display);
            if snapshot.entries.iter().any(|e| {
                (e.id != step.entry && e.name.display == entry.name.display)
                    || e.name
                        .display
                        .strip_prefix(&address)
                        .is_some_and(|tail| tail.is_empty() || tail.starts_with('/'))
            }) {
                return Err(ArchiveError::Unsupported(
                    "ambiguous archive member name".into(),
                ));
            }
            snapshot = registry.open_nested(&snapshot, step.entry, &request)?;
        }
        let view = View::from_snapshot(
            &self.path,
            snapshot,
            &limits,
            Some(&budget),
            0,
            cancel,
            None,
        )?;
        Ok((view, budget))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mount::tests::{fixture, private};
    use arcforge_core::archive::{CreateCompression, open_archive};
    use std::time::Duration;

    fn finalize(remaining: TraversalLimits) {
        let tmp = private();
        let path = fixture(tmp.path(), CreateCompression::Stored);
        let cancel = CancellationToken::new();
        let limits = ArchiveLimits::default();
        let snapshot = open_archive(&path, &FilenamePolicy::default(), &limits, &cancel).unwrap();
        let budget = TraversalBudget::new(remaining, &cancel);
        let result = View::from_snapshot(&path, snapshot, &limits, Some(&budget), 0, &cancel, None);
        assert!(
            matches!(result, Err(ArchiveError::LimitExceeded(_))),
            "{:?}",
            result.err()
        );
    }

    #[test]
    fn final_indexing_respects_the_original_deadline() {
        finalize(TraversalLimits {
            time_limit: Duration::ZERO,
            ..Default::default()
        });
    }

    #[test]
    fn final_positioned_validation_respects_the_remaining_reads() {
        finalize(TraversalLimits {
            max_read_bytes: 1,
            ..Default::default()
        });
    }
}
