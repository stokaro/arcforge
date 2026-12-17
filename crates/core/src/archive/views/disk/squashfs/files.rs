//! Validate the physical ranges once. Fragments can share a compressed
//! block. Their offsets refer to decoded bytes, never to the backing file.
use super::super::packed::Block;
use super::{ArchiveError, Index, Piece, Span, bad, le32, wide};
use std::collections::BTreeMap;

const STORED: u64 = 1 << 24;

struct Fragment {
    span: Span,
    stored: bool,
    tails: BTreeMap<u64, u64>,
    size: u64,
}

pub(super) struct Files {
    data: Span,
    page: u64,
    fragments: Vec<Fragment>,
    assigned: BTreeMap<u64, (u64, bool, u64)>,
}

pub(super) struct File<'a> {
    pub start: u64,
    pub size: u64,
    pub lengths: &'a [u8],
    pub tail: Option<(usize, u64)>,
}

fn parts(word: u64) -> Result<(u64, bool), ArchiveError> {
    let n = word & (STORED - 1);
    if word >= 2 * STORED || n == 0 {
        return Err(bad("invalid SquashFS data length"));
    }
    Ok((n, word & STORED != 0))
}

impl Files {
    pub fn new(
        ix: &mut Index<'_>,
        data_end: u64,
        page: u64,
        fragments: &[u8],
    ) -> Result<Self, ArchiveError> {
        let mut files = Self {
            data: Span::whole(data_end),
            page,
            fragments: Vec::new(),
            assigned: BTreeMap::new(),
        };
        ix.retain((fragments.len() / 16) as u64 * 256)?;
        for rec in fragments.as_chunks::<16>().0 {
            let (n, stored) = parts(le32(rec, 8))?;
            if n > page || le32(rec, 12) != 0 {
                return Err(bad("invalid SquashFS fragment"));
            }
            let span = files.claim(wide(rec, 0), n, stored, 0)?;
            files.fragments.push(Fragment {
                span,
                stored,
                tails: BTreeMap::new(),
                size: 0,
            });
        }
        Ok(files)
    }
    fn claim(&mut self, at: u64, n: u64, stored: bool, decoded: u64) -> Result<Span, ArchiveError> {
        let range = self.data.part(at, n)?;
        if at < 96 {
            return Err(bad("SquashFS data overlaps the superblock"));
        }
        let current = (range.end(), stored, decoded);
        if let Some((&start, &previous)) = self.assigned.range(..range.end()).next_back()
            && previous.0 > at
        {
            if start == at && decoded != 0 && previous == current {
                return Ok(range);
            }
            return Err(bad("overlapping SquashFS data blocks"));
        }
        self.assigned.insert(at, current);
        Ok(range)
    }

    pub fn register(&mut self, ix: &mut Index<'_>, file: &File<'_>) -> Result<(), ArchiveError> {
        let mut at = file.start;
        let mut left = file.size;
        for b in file.lengths.as_chunks::<4>().0 {
            ix.check()?;
            let word = le32(b, 0);
            let length = left.min(self.page);
            if word != 0 {
                let (n, stored) = parts(word)?;
                if n > self.page || (stored && n != length) {
                    return Err(bad("wrong SquashFS file block size"));
                }
                ix.retain(96)?;
                at = self.claim(at, n, stored, length)?.end();
            }
            left -= length;
        }
        if let Some((id, start)) = file.tail {
            let f = self
                .fragments
                .get_mut(id)
                .ok_or_else(|| bad("invalid SquashFS fragment reference"))?;
            if left == 0 || start > self.page || left > self.page - start {
                return Err(bad("invalid SquashFS fragment bounds"));
            }
            let end = start + left;
            if let Some((&a, &b)) = f.tails.range(..end).next_back()
                && b > start
            {
                if a == start && b == end {
                    return Ok(());
                }
                return Err(bad("overlapping files in a SquashFS fragment"));
            }
            ix.retain(80)?;
            f.tails.insert(start, end);
            f.size = f.size.max(end);
        } else if left != 0 {
            return Err(bad("incomplete SquashFS file"));
        }
        Ok(())
    }

    pub fn finish(&self) -> Result<(), ArchiveError> {
        for f in &self.fragments {
            let mut cursor = 0;
            for (&start, &end) in &f.tails {
                if start != cursor {
                    return Err(bad("unreferenced data in a SquashFS fragment"));
                }
                cursor = end;
            }
            if cursor == 0 || (f.stored && cursor != f.span.len) {
                return Err(bad("wrong SquashFS fragment length"));
            }
        }
        Ok(())
    }

    pub fn pieces(&self, ix: &mut Index<'_>, file: &File<'_>) -> Result<Vec<Piece>, ArchiveError> {
        let count = file.lengths.len() / 4 + usize::from(file.tail.is_some());
        // Charge before allocation, including when many names share an inode.
        ix.with_scratch((count * size_of::<Piece>()) as u64, |ix| {
            let mut pieces = Vec::with_capacity(count);
            let mut at = file.start;
            let mut left = file.size;
            for b in file.lengths.as_chunks::<4>().0 {
                ix.check()?;
                let word = le32(b, 0);
                let length = left.min(self.page);
                let piece = if word == 0 {
                    Piece::Zero(length)
                } else {
                    let (n, stored) = parts(word)?;
                    let span = self.data.part(at, n)?;
                    at = span.end();
                    if stored {
                        Piece::Source(span)
                    } else {
                        Piece::Packed(Block::new(span, length, 0, length)?)
                    }
                };
                pieces.push(piece);
                left -= length;
            }
            if let Some((id, start)) = file.tail {
                let f = &self.fragments[id];
                pieces.push(if f.stored {
                    Piece::Source(f.span.part(start, left)?)
                } else {
                    Piece::Packed(Block::new(f.span, f.size, start, left)?)
                });
            }
            Ok(pieces)
        })
    }
}
