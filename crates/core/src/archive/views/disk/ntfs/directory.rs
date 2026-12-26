//! The names in a folder: a tree of blocks, sorted by name. A short name of
//! the DOS form is a second name of a file in the same folder.
use super::record::{File, Stream, restore};
use super::runs::Runs;
use super::{ArchiveError, Claims, Index, Shape, bad, le16, le32, le64, number};
use std::collections::HashSet;

/// The forms of a name. One of form 0 follows the rules of Unix, as further
/// names of a file do, and one of form 3 is long and short at once.
pub(super) const LONG: u8 = 1;
pub(super) const SHORT: u8 = 2;

/// Deeper than the index of any folder.
const MAX_DEPTH: usize = 32;

pub(super) struct Child {
    pub reference: u64,
    /// The stored name in UTF-16.
    pub name: Vec<u8>,
    pub form: u8,
    pub folder: bool,
}

/// The name and the form in a `$FILE_NAME` value.
pub(super) fn name(key: &[u8]) -> Result<(&[u8], u8), ArchiveError> {
    let wrong = || bad("a file name has a wrong length");
    let length = usize::from(*key.get(64).ok_or_else(wrong)?);
    let name = key.get(66..66 + 2 * length).ok_or_else(wrong)?;
    if name.is_empty() {
        return Err(wrong());
    }
    Ok((name, key[65]))
}

struct Walk<'a> {
    shape: &'a Shape,
    folder: u64,
    blocks: Option<Runs>,
    /// The size of a block, and how its numbers count.
    size: u64,
    seen: HashSet<u64>,
    found: Vec<Child>,
    damage: Option<ArchiveError>,
}

/// The names in `folder`, and the first problem that can hide some.
pub(super) fn read(
    ix: &mut Index<'_>,
    shape: &Shape,
    claims: &mut Claims,
    folder: &File,
) -> Result<(Vec<Child>, Option<ArchiveError>), ArchiveError> {
    let Some(Stream::Inline(root)) = folder.stream(ix, shape, 0x90, "$I30")? else {
        return Err(bad("it has no index of names"));
    };
    if root.len() < 32 || le32(&root, 0) != 0x30 {
        return Err(bad("its index has a wrong header"));
    }
    let mut walk = Walk {
        shape,
        folder: folder.reference,
        blocks: None,
        size: le32(&root, 8),
        seen: HashSet::new(),
        found: Vec::new(),
        damage: None,
    };
    if !walk.size.is_power_of_two() || !(512..=65536).contains(&walk.size) {
        return Err(bad("its index has blocks of a wrong size"));
    }
    match folder.stream(ix, shape, 0xa0, "$I30") {
        Ok(Some(Stream::Mapped(runs))) => {
            runs.claim(ix, shape, claims, number(folder.reference))?;
            walk.blocks = Some(runs);
        }
        Ok(_) => {}
        Err(error) => walk.keep(error)?,
    }
    if let Err(error) = walk.node(ix, &root, 16, 0) {
        walk.keep(error)?;
    }
    let long: HashSet<u64> = walk
        .found
        .iter()
        .filter(|child| child.form != SHORT)
        .map(|child| child.reference)
        .collect();
    walk.found
        .retain(|child| child.form != SHORT || !long.contains(&child.reference));
    Ok((walk.found, walk.damage))
}

impl Walk<'_> {
    /// Go on after damage of one block, and end on anything else.
    fn keep(&mut self, error: ArchiveError) -> Result<(), ArchiveError> {
        if !matches!(error, ArchiveError::InvalidArchive(_)) {
            return Err(error);
        }
        self.damage.get_or_insert(error);
        Ok(())
    }

    fn block(&mut self, ix: &mut Index<'_>, number: u64, depth: usize) -> Result<(), ArchiveError> {
        // Small blocks in large clusters are counted in units of 512 bytes.
        let scale = if self.shape.unit <= self.size {
            self.shape.unit
        } else {
            512
        };
        let at = number
            .checked_mul(scale)
            .filter(|at| at.is_multiple_of(self.size))
            .ok_or_else(|| bad("its index points to no block"))?;
        if depth > MAX_DEPTH || !self.seen.insert(number) {
            return Err(bad("its index has a block twice"));
        }
        ix.retain(32)?;
        let runs = self
            .blocks
            .as_ref()
            .ok_or_else(|| bad("the blocks of its index are missing"))?;
        let mut data = runs.read(ix, self.shape, at, self.size)?;
        restore(self.shape, &mut data, b"INDX")?;
        if le64(&data, 16) != number {
            return Err(bad("its index points to the block of another place"));
        }
        self.node(ix, &data, 24, depth)
    }

    /// The entries of a node whose header is at `base`, in their order: the
    /// names before an entry are in the block it points to.
    fn node(
        &mut self,
        ix: &mut Index<'_>,
        data: &[u8],
        base: usize,
        depth: usize,
    ) -> Result<(), ArchiveError> {
        let wrong = || bad("its index has a wrong entry");
        let mut at = le32(data, base) as usize;
        let end = le32(data, base + 4) as usize;
        let entries = data.get(base..base + end).ok_or_else(wrong)?;
        loop {
            ix.check()?;
            let entry = entries
                .get(at..)
                .filter(|e| e.len() >= 16)
                .ok_or_else(wrong)?;
            let len = le16(entry, 8) as usize;
            let key = le16(entry, 10) as usize;
            let flags = le16(entry, 12);
            if len < 16 || !len.is_multiple_of(8) || len > entry.len() || 16 + key > len {
                return Err(wrong());
            }
            if flags & 1 != 0 {
                if len < 24 {
                    return Err(wrong());
                }
                if let Err(error) = self.block(ix, le64(entry, len - 8), depth + 1) {
                    self.keep(error)?;
                }
            }
            if flags & 2 != 0 {
                return Ok(());
            }
            at += len;
            let key = &entry[16..16 + key];
            let (name, form) = name(key)?;
            if number(le64(key, 0)) != number(self.folder) {
                self.keep(bad("its index has the name of an item in another folder"))?;
                continue;
            }
            ix.retain((size_of::<Child>() * 2 + name.len()) as u64)?;
            self.found.push(Child {
                reference: le64(entry, 0),
                name: name.to_vec(),
                form,
                folder: le32(key, 56) & 0x1000_0000 != 0,
            });
        }
    }
}
