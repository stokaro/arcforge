//! Both the classic block map and the ext4 tree produce ordered, owned
//! ranges. Zero runs consume logical output only.
use super::{ArchiveError, Index, Piece, Span, Volume, bad, check, le16, le32};

pub(super) fn read(
    ix: &mut Index<'_>,
    v: &mut Volume,
    i: &[u8],
    size: u64,
    seed: Option<u32>,
) -> Result<Vec<Piece>, ArchiveError> {
    let total = size.div_ceil(v.block);
    if total > 1 << 32 {
        return Err(bad("ext file size exceeds logical address space"));
    }
    let mut m = Mapping {
        v,
        seed,
        parts: Vec::new(),
        cursor: 0,
        claimed: 0,
        total,
    };
    if le32(i, 32) & 0x80000 != 0 {
        if !m.v.extents {
            return Err(bad("unexpected extent tree"));
        }
        let tree = &i[40..100];
        m.extent(ix, tree, le16(tree, 6), 0..1 << 32, true)?;
        m.hole(ix, total - m.cursor)?;
    } else {
        let per = m.v.block / 4;
        if total > 12 + per + per.pow(2) + per.pow(3) {
            return Err(bad("file size exceeds the ext block map"));
        }
        for slot in 0..15usize {
            let depth = slot.saturating_sub(11) as u32;
            m.pointer(ix, le32(i, 40 + slot * 4), depth)?;
        }
    }
    let sectors = le32(i, 28) | (le16(i, 116) << 32);
    if m.cursor != total || sectors != m.claimed * (m.v.block / 512) {
        return Err(bad("unexpected ext block count for file size"));
    }
    if !size.is_multiple_of(m.v.block) {
        let spare = m.v.block - size % m.v.block;
        match m.parts.last_mut() {
            Some(Piece::Source(s)) => s.len -= spare,
            Some(Piece::Zero(n)) => *n -= spare,
            _ => return Err(bad("missing last ext block")),
        }
    }
    Ok(m.parts)
}

struct Mapping<'a> {
    v: &'a mut Volume,
    seed: Option<u32>,
    parts: Vec<Piece>,
    cursor: u64,
    claimed: u64,
    total: u64,
}

impl Mapping<'_> {
    fn take(&mut self, ix: &Index<'_>, id: u64, n: u64) -> Result<Span, ArchiveError> {
        if id == 0 {
            return Err(bad("invalid ext block zero"));
        }
        let area = self.v.claim_blocks(ix, id, n)?;
        self.claimed += n;
        Ok(area)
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
        if id == 0 {
            return self.hole(ix, left.min((self.v.block / 4).pow(depth)));
        }
        if left == 0 {
            return Err(bad("ext block map exceeds file size"));
        }
        let area = self.take(ix, id, 1)?;
        if depth == 0 {
            return self.append(ix, area);
        }
        let buffer = ix.read(area)?;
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
            || capacity != (b.len() - 12) / 12
            || count > capacity
            || count == 0 && (!root || depth > 0)
        {
            return Err(bad("invalid ext4 extent header"));
        }
        if !root && let Some(seed) = self.seed {
            check::extent(seed, b, 12 + capacity * 12)?;
        }
        let items = &b[12..].as_chunks::<12>().0[..count];
        for (i, key) in items.iter().enumerate() {
            ix.check()?;
            let start = le32(key, 0);
            let end = items.get(i + 1).map_or(range.end, |k| le32(k, 0));
            if start < range.start
                || start < self.cursor
                || end <= start
                || end > range.end
                || !root && i == 0 && start != range.start
            {
                return Err(bad("unordered ext4 extents"));
            }
            if depth > 0 {
                let id = le32(key, 4) | (le16(key, 8) << 32);
                let node = self.take(ix, id, 1)?;
                let data = ix.read(node)?;
                self.extent(ix, &data, depth - 1, start..end, false)?;
                continue;
            }
            let encoded = le16(key, 4);
            let unwritten = encoded > 32768;
            let n = if unwritten { encoded - 32768 } else { encoded };
            if n == 0 || n > end - start || !unwritten && start + n > self.total {
                return Err(bad("invalid ext4 extent length"));
            }
            let id = le32(key, 8) | (le16(key, 6) << 32);
            let area = self.take(ix, id, n)?;
            self.hole(ix, start.min(self.total) - self.cursor)?;
            if unwritten {
                self.hole(ix, n.min(self.total - self.cursor))?;
            } else {
                self.append(ix, area)?;
            }
        }
        Ok(())
    }
}
