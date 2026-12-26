//! Both the classic block map and the ext4 tree produce ordered, owned
//! ranges. Zero runs consume logical output only. Blocks past the end of
//! the item are not read: ext4 reserves space there, and keeps the hash tree
//! of a verity file in them.
use super::{ArchiveError, Index, Inode, Piece, Span, Volume, bad, check, le16, le32};

const EXTENTS: u64 = 0x80000;

/// The longest file: 2^32 blocks of 64 KiB.
pub(super) const MOST: u64 = 1 << 48;

/// The data of `inode`. The blocks of a `known` inode are claimed already: it
/// is another name of the same file.
pub(super) fn read(
    ix: &mut Index<'_>,
    v: &mut Volume,
    inode: &Inode,
    known: bool,
) -> Result<Vec<Piece>, ArchiveError> {
    let size = inode.size;
    let total = size.div_ceil(v.block);
    if total > 1 << 32 {
        return Err(bad("its size is more than a file can have"));
    }
    let owner = (!known).then_some(inode.number);
    let data = owner.filter(|_| !v.shares_blocks());
    let mut m = Mapping {
        v,
        seed: inode.seed,
        parts: Vec::new(),
        cursor: 0,
        total,
        owner,
        data,
    };
    let map = inode.map();
    if inode.flags & EXTENTS != 0 {
        m.extent(ix, map, le16(map, 6), 0..1 << 32, true)?;
    } else {
        for slot in 0..15usize {
            let depth = slot.saturating_sub(11) as u32;
            m.pointer(ix, le32(map, slot * 4), depth)?;
        }
        if m.cursor < total {
            return Err(bad("its size is more than its block map can hold"));
        }
    }
    m.hole(ix, total - m.cursor)?;
    if !size.is_multiple_of(m.v.block) {
        let spare = m.v.block - size % m.v.block;
        match m.parts.last_mut() {
            Some(Piece::Source(s)) => s.len -= spare,
            Some(Piece::Zero(n)) => *n -= spare,
            _ => return Err(bad("its last block is missing")),
        }
    }
    Ok(m.parts)
}

struct Mapping<'a> {
    v: &'a mut Volume,
    seed: Option<u32>,
    parts: Vec<Piece>,
    cursor: u64,
    total: u64,
    /// Who has the blocks of the map, and those of the data.
    owner: Option<u64>,
    data: Option<u64>,
}

impl Mapping<'_> {
    /// A block of the map itself. One that something else has is not
    /// followed, so no map can go through the same block again and again.
    fn node(&mut self, ix: &mut Index<'_>, id: u64) -> Result<Vec<u8>, ArchiveError> {
        let area = self.v.blocks(ix, id, 1, None)?;
        if let Some(owner) = self.owner
            && !self.v.claims.take(ix, id, 1, owner)?
        {
            return Err(bad("its blocks belong to another item as well"));
        }
        ix.read(area)
    }

    fn hole(&mut self, ix: &mut Index<'_>, n: u64) -> Result<(), ArchiveError> {
        if n == 0 {
            return Ok(());
        }
        let len = n * self.v.block;
        if let Some(Piece::Zero(size)) = self.parts.last_mut() {
            *size += len;
        } else {
            ix.retain(2 * size_of::<Piece>() as u64)?;
            self.parts.push(Piece::Zero(len));
        }
        self.cursor += n;
        Ok(())
    }

    fn append(&mut self, ix: &mut Index<'_>, area: Span) -> Result<(), ArchiveError> {
        if let Some(Piece::Source(last)) = self.parts.last_mut()
            && last.end() == area.at
        {
            last.len += area.len;
        } else {
            ix.retain(2 * size_of::<Piece>() as u64)?;
            self.parts.push(Piece::Source(area));
        }
        self.cursor += area.len / self.v.block;
        Ok(())
    }

    /// The depth comes only from the fixed slots in i_block. A null
    /// indirect pointer accounts for its whole logical subtree.
    fn pointer(&mut self, ix: &mut Index<'_>, id: u64, depth: u32) -> Result<(), ArchiveError> {
        let left = self.total - self.cursor;
        if left == 0 {
            return Ok(());
        }
        if id == 0 {
            return self.hole(ix, left.min((self.v.block / 4).pow(depth)));
        }
        if depth == 0 {
            let area = self.v.blocks(ix, id, 1, self.data)?;
            return self.append(ix, area);
        }
        let buffer = self.node(ix, id)?;
        for word in buffer.as_chunks::<4>().0 {
            self.pointer(ix, u32::from_le_bytes(*word).into(), depth - 1)?;
        }
        Ok(())
    }

    /// The root has four slots. External nodes fit one block with the
    /// checksum immediately beyond the last slot. Bound recursion even if
    /// the header claims an impossible depth.
    fn extent(
        &mut self,
        ix: &mut Index<'_>,
        b: &[u8],
        depth: u64,
        range: std::ops::Range<u64>,
        root: bool,
    ) -> Result<(), ArchiveError> {
        let count = le16(b, 2) as usize;
        let capacity = le16(b, 4) as usize;
        if le16(b, 0) != 0xf30a
            || depth > 5
            || le16(b, 6) != depth
            || capacity > (b.len() - 12) / 12
            || count > capacity
            || count == 0 && depth > 0
        {
            return Err(bad("its extent tree has a wrong header"));
        }
        if !root && let Some(seed) = self.seed {
            check::extent(seed, b, 12 + capacity * 12)?;
        }
        let items = &b[12..].as_chunks::<12>().0[..count];
        for (i, key) in items.iter().enumerate() {
            ix.check()?;
            let start = le32(key, 0);
            let end = items.get(i + 1).map_or(range.end, |k| le32(k, 0));
            if start < range.start || end <= start || end > range.end {
                return Err(bad("its extents are not in order"));
            }
            if depth > 0 {
                let id = le32(key, 4) | (le16(key, 8) << 32);
                let node = self.node(ix, id)?;
                self.extent(ix, &node, depth - 1, start..end, false)?;
                continue;
            }
            // A length over 32768 marks space that was reserved and never
            // written. It reads as zeros.
            let encoded = le16(key, 4);
            let unwritten = encoded > 32768;
            let n = if unwritten { encoded - 32768 } else { encoded };
            if n == 0 || n > end - start {
                return Err(bad("an extent has a wrong length"));
            }
            let id = le32(key, 8) | (le16(key, 6) << 32);
            let area = self.v.blocks(ix, id, n, self.data)?;
            self.hole(ix, start.min(self.total).saturating_sub(self.cursor))?;
            let n = n.min(self.total - self.cursor);
            if unwritten {
                self.hole(ix, n)?;
            } else if n > 0 {
                self.append(ix, area.part(0, n * self.v.block)?)?;
            }
        }
        Ok(())
    }
}
