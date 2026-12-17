//! Only live directory keys can name files. A matching MFT sequence
//! and FILE_NAME are required before the referenced record is published.
use super::{
    ArchiveError, Index, Record, Shape, bad, le16, le32, le64, number, record, remove_bit,
};
use std::collections::VecDeque;

pub(super) struct Child {
    pub reference: u64,
    pub parent: u64,
    pub folder: String,
    pub original: Vec<u8>,
}

pub(super) fn filename(key: &[u8]) -> Result<&[u8], ArchiveError> {
    if key.len() < 66 || key[64] == 0 || 66 + usize::from(key[64]) * 2 != key.len() || key[65] > 3 {
        return Err(bad("invalid NTFS file name length"));
    }
    Ok(&key[66..])
}

struct Walk<'a> {
    parent: u64,
    folder: &'a str,
    queue: &'a mut VecDeque<Child>,
    blocks: Vec<u64>,
}

pub(super) fn enqueue(
    ix: &mut Index<'_>,
    shape: &Shape,
    record: &Record,
    folder: &str,
    queue: &mut VecDeque<Child>,
) -> Result<(), ArchiveError> {
    let root = record.get(0x90, "$I30")?.inline()?;
    if root.len() < 32
        || le32(root, 0) != 0x30
        || le32(root, 4) != 1
        || le32(root, 8) != shape.index
    {
        return Err(bad("invalid NTFS name index root"));
    }
    let mut walk = Walk {
        parent: record.reference,
        folder,
        queue,
        blocks: vec![],
    };
    walk.scan(ix, root, 16, 32)?;
    if walk.blocks.is_empty() {
        if record.attrs.iter().any(|a| matches!(a.kind, 0xa0 | 0xb0)) {
            return Err(bad("unreferenced NTFS index allocation"));
        }
        return Ok(());
    }
    let allocation = record.get(0xa0, "$I30")?.runs()?;
    if !allocation.size.is_multiple_of(shape.index) {
        return Err(bad("partial NTFS index block"));
    }
    let count = allocation.size / shape.index;
    ix.with_scratch(shape.index, |ix| {
        let mut bitmap = record.get(0xb0, "$I30")?.bitmap(ix, count)?;
        while let Some(vcn) = walk.blocks.pop() {
            let scale = if shape.unit <= shape.index {
                shape.unit
            } else {
                512
            };
            let pos = vcn
                .checked_mul(scale)
                .ok_or_else(|| bad("NTFS index block offset overflow"))?;
            if !pos.is_multiple_of(shape.index)
                || pos >= allocation.size
                || !remove_bit(&mut bitmap, pos / shape.index)
            {
                return Err(bad("invalid or repeated NTFS index block"));
            }
            let mut buf = allocation.read(ix, pos, shape.index)?;
            let end = record::restore(&mut buf, b"INDX", 40)?;
            if le64(&buf, 16) != vcn {
                return Err(bad("wrong NTFS index block number"));
            }
            walk.scan(ix, &buf, 24, end)?;
        }
        if bitmap.iter().any(|v| *v != 0) {
            return Err(bad("unreachable NTFS index block"));
        }
        Ok(())
    })
}

impl Walk<'_> {
    fn scan(
        &mut self,
        ix: &mut Index<'_>,
        buf: &[u8],
        base: usize,
        min: usize,
    ) -> Result<(), ArchiveError> {
        let mut at = le32(buf, base) as usize;
        let end = le32(buf, base + 4) as usize;
        let allocated = le32(buf, base + 8) as usize;
        let children = buf[base + 12];
        if at < 16
            || base + at < min
            || !at.is_multiple_of(8)
            || at >= end
            || end > allocated
            || allocated > buf.len() - base
            || children > 1
        {
            return Err(bad("invalid NTFS index bounds"));
        }
        let entries = &buf[base..base + end];
        while at < end {
            ix.check()?;
            let entry = &entries[at..];
            if entry.len() < 16 {
                return Err(bad("short NTFS index entry"));
            }
            let len = le16(entry, 8) as usize;
            let name_len = le16(entry, 10) as usize;
            let flags = le16(entry, 12);
            let end_key = 16 + name_len;
            let child = flags & 1 != 0;
            let last = flags & 2 != 0;
            if flags > 3
                || child != (children == 1)
                || len > entry.len()
                || !len.is_multiple_of(8)
                || end_key + if child { 8 } else { 0 } > len
                || last != (name_len == 0)
            {
                return Err(bad("invalid NTFS index entry"));
            }
            if child {
                ix.retain(16)?;
                self.blocks.push(le64(entry, len - 8));
            }
            at += len;
            if last {
                if at != end {
                    return Err(bad("early end of NTFS index entries"));
                }
                return Ok(());
            }
            let key = &entry[16..end_key];
            let original = filename(key)?;
            if le64(key, 0) != self.parent {
                return Err(bad("wrong NTFS index parent reference"));
            }
            let reference = le64(entry, 0);
            let id = number(reference);
            if id < 16 {
                if number(self.parent) != 5 || id > 11 {
                    return Err(bad("unexpected NTFS system reference"));
                }
            } else if number(self.parent) != 11 {
                ix.check_count(1)?;
            }
            ix.retain((size_of::<Child>() * 2 + self.folder.len() + original.len()) as u64)?;
            self.queue.push_back(Child {
                reference,
                parent: self.parent,
                folder: self.folder.into(),
                original: original.to_vec(),
            })
        }
        Err(bad("missing NTFS index end marker"))
    }
}
