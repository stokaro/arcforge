//! Which blocks of a volume already belong to something. Two files in one
//! block contradict each other, and at least one of them is wrong.
use super::{ArchiveError, Index};
use std::collections::BTreeMap;

/// Ranges of blocks by their start, apart from each other. Neighbors are
/// joined, so the map grows with the fragments of a volume, not its size.
#[derive(Default)]
pub(super) struct Claims(BTreeMap<u64, u64>);

impl Claims {
    /// Take `count` blocks from `start` on. `false` if a part of them is
    /// taken: nothing changes then.
    pub fn take(
        &mut self,
        ix: &mut Index<'_>,
        start: u64,
        count: u64,
    ) -> Result<bool, ArchiveError> {
        let Some(end) = start.checked_add(count) else {
            return Ok(false);
        };
        if count == 0 {
            return Ok(true);
        }
        let before = self.0.range(..end).next_back().map(|(&a, &b)| (a, b));
        if before.is_some_and(|(_, last)| last > start) {
            return Ok(false);
        }
        let end = self.0.remove(&end).unwrap_or(end);
        match before {
            Some((first, last)) if last == start => {
                self.0.insert(first, end);
            }
            _ => {
                ix.retain(48)?;
                self.0.insert(start, end);
            }
        }
        Ok(true)
    }
}
