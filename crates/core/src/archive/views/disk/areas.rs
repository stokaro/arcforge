//! The parts of an image that its tables point to. Two pointers to one place
//! contradict each other, except for compressed data, which can share a sector.
use super::{ArchiveError, Index, Span, bad};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Areas {
    /// Where tables are. A table that is there twice would repeat all that it
    /// points to, so that is found at once.
    tables: HashSet<u64>,
    whole: Vec<(u64, u64)>,
    packed: Vec<(u64, u64)>,
    /// What the index counts for the lists.
    held: u64,
}

impl Areas {
    pub fn add_table(&mut self, ix: &mut Index<'_>, area: Span) -> Result<(), ArchiveError> {
        const ENTRY: u64 = 2 * size_of::<u64>() as u64;
        ix.retain(ENTRY)?;
        self.held += ENTRY;
        if !self.tables.insert(area.at) {
            return Err(repeated());
        }
        self.add(ix, area)
    }

    pub fn add(&mut self, ix: &mut Index<'_>, area: Span) -> Result<(), ArchiveError> {
        self.held += push(ix, &mut self.whole, area, false)?;
        Ok(())
    }

    /// Add data that can begin in the sector where the data before it ends.
    pub fn add_packed(&mut self, ix: &mut Index<'_>, area: Span) -> Result<(), ArchiveError> {
        self.held += push(ix, &mut self.packed, area, true)?;
        Ok(())
    }

    /// Check that nothing was added twice. The result is every place in
    /// order, for a caller that looks at it once.
    pub fn finish(mut self, ix: &mut Index<'_>) -> Result<Vec<(u64, u64)>, ArchiveError> {
        ix.release(self.held);
        ix.check()?;
        self.packed.sort_unstable();
        self.packed.dedup_by(|next, last| {
            let shared = next.0 < last.1;
            if shared {
                last.1 = last.1.max(next.1);
            }
            shared
        });
        self.whole.append(&mut self.packed);
        self.whole.sort_unstable();
        ix.check()?;
        if self.whole.windows(2).any(|pair| pair[0].1 > pair[1].0) {
            return Err(repeated());
        }
        Ok(self.whole)
    }
}

fn repeated() -> ArchiveError {
    bad("overlapping disk image tables or data")
}

fn push(
    ix: &mut Index<'_>,
    list: &mut Vec<(u64, u64)>,
    area: Span,
    shares: bool,
) -> Result<u64, ArchiveError> {
    // The vector doubles, and both lists end up in one.
    const ENTRY: u64 = 4 * size_of::<(u64, u64)>() as u64;
    let (at, end) = (area.at, area.end());
    if let Some(last) = list.last_mut()
        && (last.1 == at || shares && last.0 <= at && at < last.1)
    {
        last.1 = last.1.max(end);
        return Ok(0);
    }
    ix.retain(ENTRY)?;
    list.push((at, end));
    Ok(ENTRY)
}
