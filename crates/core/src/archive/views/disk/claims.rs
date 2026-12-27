//! Which blocks of a volume belong to which item. Two items with the same
//! block contradict each other. Which of them is right is not known: an old
//! inode on a volume that was not unmounted cleanly can point to blocks that
//! a new file has now. So all of them are marked.
use super::{ArchiveError, Index};
use crate::archive::{EntryId, EntryKind};
use std::collections::{BTreeMap, HashSet};

/// The owner of what the file system keeps for itself. It is not in the list.
pub(super) const SYSTEM: u64 = 0;
/// The owner of blocks that several items have, which are all noted.
const SEVERAL: u64 = u64::MAX;

/// Ranges of blocks by their start, apart from each other, with their end and
/// their owner. Neighbors of one owner are joined, so the map grows with the
/// fragments of a volume, not its size.
#[derive(Default)]
pub(super) struct Claims {
    ranges: BTreeMap<u64, (u64, u64)>,
    /// The owners of blocks that something else has as well.
    shared: HashSet<u64>,
}

impl Claims {
    /// Give the `count` blocks from `start` on to `owner`. `false` if a part
    /// of them has an owner. All of the owners are noted then.
    pub fn take(
        &mut self,
        ix: &mut Index<'_>,
        start: u64,
        count: u64,
        owner: u64,
    ) -> Result<bool, ArchiveError> {
        let end = start.saturating_add(count);
        if start == end {
            return Ok(true);
        }
        let (mut first, mut last) = (start, end);
        let mut free = true;
        while let Some((&at, &(until, other))) = self.ranges.range(..end).next_back()
            && until > start
        {
            ix.check()?;
            // The whole range has one owner, who is noted. So the rest of it
            // needs no owner of its own.
            self.note(ix, other)?;
            self.ranges.remove(&at);
            (first, last) = (first.min(at), last.max(until));
            free = false;
        }
        if !free {
            self.note(ix, owner)?;
            self.ranges.insert(first, (last, SEVERAL));
            return Ok(false);
        }
        if let Some(&(until, other)) = self.ranges.get(&end)
            && other == owner
        {
            self.ranges.remove(&end);
            last = until;
        }
        match self.ranges.range_mut(..start).next_back() {
            Some((_, (until, other))) if *until == start && *other == owner => *until = last,
            _ => {
                ix.retain(56)?;
                self.ranges.insert(start, (last, owner));
            }
        }
        Ok(true)
    }

    /// The ranges by their start, with their end and their owner.
    pub fn ranges(&self) -> impl Iterator<Item = (u64, u64, u64)> {
        self.ranges
            .iter()
            .map(|(&start, &(end, owner))| (start, end, owner))
    }

    fn note(&mut self, ix: &mut Index<'_>, owner: u64) -> Result<(), ArchiveError> {
        if !matches!(owner, SYSTEM | SEVERAL) && self.shared.insert(owner) {
            ix.retain(32)?;
        }
        Ok(())
    }

    /// Mark all of `items`, entries with their owner, that have blocks of
    /// something else. `top` is the folder that has no entry. `blocks` is what
    /// the file system calls them.
    pub fn mark(
        &self,
        ix: &mut Index<'_>,
        items: &[(EntryId, u64)],
        top: u64,
        blocks: &str,
    ) -> Result<(), ArchiveError> {
        if self.shared.is_empty() {
            return Ok(());
        }
        let folder = |name: &str| {
            format!(
                "{name} is damaged, and names in it can be wrong: its {blocks} belong to another item as well."
            )
        };
        if self.shared.contains(&top) {
            ix.damaged(folder("The top folder of the volume"));
        }
        for &(id, owner) in items {
            if !self.shared.contains(&owner) {
                continue;
            }
            ix.check()?;
            let row = ix.row_mut(id);
            if row.kind == EntryKind::Directory {
                let sentence = folder(&format!("The folder “{}”", row.name.display));
                row.warnings.push(folder("The folder"));
                ix.damaged(sentence);
            } else {
                let reason = format!("Damaged: its {blocks} belong to another item as well.");
                ix.not_read(id, reason, true)?;
            }
        }
        Ok(())
    }
}
