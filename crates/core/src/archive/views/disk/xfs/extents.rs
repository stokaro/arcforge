//! The map of a file, a folder or a long link: extents in the order of the
//! file. Space that was reserved and never written reads as zeros.
use super::inode::{Fork, Form, Inode};
use super::{ArchiveError, Index, Piece, Span, Volume, bad, be16, be32, be64};

/// No file needs a deeper tree.
const DEEPEST: u64 = 8;

#[derive(Clone, Copy, Debug)]
pub(super) struct Extent {
    /// The first block of the file, or folder, that it has.
    pub first: u64,
    pub count: u64,
    /// The number of its first block on the volume.
    pub block: u64,
    pub unwritten: bool,
}

impl Extent {
    fn parse(record: &[u8]) -> Self {
        let (high, low) = (be64(record, 0), be64(record, 8));
        Self {
            first: high << 1 >> 10,
            count: low & 0x1f_ffff,
            block: (high & 0x1ff) << 43 | low >> 21,
            unwritten: high >> 63 != 0,
        }
    }
}

/// The extents of an area of `inode`. Each block of the map gets the inode as
/// its owner, unless the map was read before.
pub(super) fn read(
    ix: &mut Index<'_>,
    v: &mut Volume,
    inode: &Inode,
    fork: Fork<'_>,
    first: bool,
) -> Result<Vec<Extent>, ArchiveError> {
    let mut map = Map {
        v,
        inode: inode.number,
        claims: first,
        found: Vec::new(),
    };
    match fork.form {
        Form::Extents => {
            let bytes = usize::try_from(fork.extents)
                .ok()
                .and_then(|count| count.checked_mul(16))
                .and_then(|len| fork.bytes.get(..len))
                .ok_or_else(|| bad("its inode has room for fewer extents"))?;
            map.records(ix, bytes)?;
        }
        Form::Tree => {
            let level = be16(fork.bytes, 0);
            if level == 0 || level > DEEPEST {
                return Err(bad("the tree of its extents has a wrong height"));
            }
            map.node(ix, &fork.bytes[4..], be16(fork.bytes, 2), level)?;
        }
        _ => return Err(bad("its inode has no extents")),
    }
    if map.found.len() as u64 != fork.extents {
        return Err(bad("it has another number of extents than its inode says"));
    }
    Ok(map.found)
}

struct Map<'a> {
    v: &'a mut Volume,
    inode: u64,
    claims: bool,
    found: Vec<Extent>,
}

impl Map<'_> {
    fn records(&mut self, ix: &mut Index<'_>, records: &[u8]) -> Result<(), ArchiveError> {
        ix.check()?;
        let records = records.as_chunks::<16>().0;
        ix.retain(2 * size_of_val(records) as u64 * 2)?;
        for record in records {
            let extent = Extent::parse(record);
            let last = self.found.last();
            let free = last.map_or(0, |last| last.first + last.count);
            if extent.count == 0 || extent.first < free {
                return Err(bad("its extents are not in order"));
            }
            self.found.push(extent);
        }
        Ok(())
    }

    /// The numbers behind the keys of a node, whose area has room for as many
    /// keys as numbers.
    fn node(
        &mut self,
        ix: &mut Index<'_>,
        area: &[u8],
        count: u64,
        level: u64,
    ) -> Result<(), ArchiveError> {
        let room = area.len() / 16;
        if count == 0 || count > room as u64 {
            return Err(bad("the tree of its extents has a wrong node"));
        }
        for number in area[room * 8..]
            .as_chunks::<8>()
            .0
            .iter()
            .take(count as usize)
        {
            let number = u64::from_be_bytes(*number);
            let place = self.v.region(number, 1)?;
            // A block that something else has is not followed, so no map can go
            // through the same one again and again.
            if self.claims && !self.v.claims.take(ix, number, 1, self.inode)? {
                return Err(bad("its blocks belong to another item as well"));
            }
            let block = ix.read(place)?;
            let (magic, header) = if self.v.is_v5 {
                (b"BMA3", 72)
            } else {
                (b"BMAP", 24)
            };
            let level = level - 1;
            if block[..4] != *magic || be16(&block, 4) != level {
                return Err(bad("the tree of its extents has a wrong block"));
            }
            self.v
                .check(&block, (64, 40, 56), self.inode)
                .map_err(bad)?;
            let count = be16(&block, 6);
            if level > 0 {
                self.node(ix, &block[header..], count, level)?;
            } else {
                let records = block[header..]
                    .get(..count as usize * 16)
                    .ok_or_else(|| bad("the tree of its extents has a wrong block"))?;
                self.records(ix, records)?;
            }
        }
        Ok(())
    }
}

/// The data of a file. Its blocks go to it, unless files can share them.
pub(super) fn contents(
    ix: &mut Index<'_>,
    v: &mut Volume,
    inode: &Inode,
    first: bool,
) -> Result<Vec<Piece>, ArchiveError> {
    let fork = inode.data()?;
    if fork.form == Form::Local {
        // No program writes such a file, and the format has room for it.
        let data = fork.bytes.get(..inode.size as usize);
        let data = data.ok_or_else(|| bad("its inode has no room for its data"))?;
        return Ok(vec![Piece::Ready(data.to_vec())]);
    }
    let extents = read(ix, v, inode, fork, first)?;
    let owns = first && !inode.shares(v);
    let mut parts: Vec<Piece> = Vec::new();
    let mut at = 0;
    let total = inode.size.div_ceil(v.block);
    let mut push = |ix: &mut Index<'_>, piece: Piece| {
        match (parts.last_mut(), &piece) {
            (Some(Piece::Zero(last)), Piece::Zero(len)) => *last += len,
            (Some(Piece::Source(last)), Piece::Source(area)) if last.end() == area.at => {
                last.len += area.len;
            }
            _ => {
                ix.retain(2 * size_of::<Piece>() as u64)?;
                parts.push(piece);
            }
        }
        Ok::<_, ArchiveError>(())
    };
    for extent in &extents {
        let area = v.region(extent.block, extent.count)?;
        if owns {
            v.claims
                .take(ix, extent.block, extent.count, inode.number)?;
        }
        // Space can be reserved behind the end.
        let start = extent.first.min(total);
        let end = (extent.first + extent.count).min(total);
        if start > at {
            push(ix, Piece::Zero((start - at) * v.block))?;
        }
        if end > start {
            let len = (end * v.block).min(inode.size) - start * v.block;
            let piece = if extent.unwritten {
                Piece::Zero(len)
            } else {
                Piece::Source(area.part(0, len)?)
            };
            push(ix, piece)?;
        }
        at = at.max(end);
    }
    if at * v.block < inode.size {
        push(ix, Piece::Zero(inode.size - at * v.block))?;
    }
    Ok(parts)
}

/// The target of a link, which is in the inode when it fits there.
pub(super) fn target(
    ix: &mut Index<'_>,
    v: &mut Volume,
    inode: &Inode,
    first: bool,
) -> Result<Vec<u8>, ArchiveError> {
    const HEADER: usize = 56;
    let wrong = || bad("the target of the link has a wrong length");
    let fork = inode.data()?;
    let size = usize::try_from(inode.size).map_err(|_| wrong())?;
    if fork.form == Form::Local {
        return fork.bytes.get(..size).map(<[u8]>::to_vec).ok_or_else(wrong);
    }
    let mut target = Vec::new();
    for extent in read(ix, v, inode, fork, first)? {
        let area = v.region(extent.block, extent.count)?;
        if first {
            v.claims
                .take(ix, extent.block, extent.count, inode.number)?;
        }
        if target.len() >= size {
            break;
        }
        // One target has a few blocks at most.
        let bytes = ix.read(Span {
            len: area.len.min(128 << 10),
            ..area
        })?;
        let bytes = if v.is_v5 {
            v.check(&bytes, (12, 16, 32), inode.number).map_err(bad)?;
            let len = be32(&bytes, 8) as usize;
            let fits = bytes[..4] == *b"XSLM" && be32(&bytes, 4) as usize == target.len();
            bytes[HEADER..]
                .get(..len)
                .filter(|_| fits)
                .ok_or_else(wrong)?
        } else {
            &bytes
        };
        target.extend(&bytes[..bytes.len().min(size - target.len())]);
    }
    if target.len() != size {
        return Err(wrong());
    }
    Ok(target)
}
