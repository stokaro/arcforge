//! Where the blocks of a file are. Fragments can share a compressed
//! block. Their offsets refer to decoded bytes, never to the backing file.
use super::super::packed::Block;
use super::{ArchiveError, Codec, HEADER, Index, Piece, Span, bad, le32, le64};

const STORED: u64 = 1 << 24;

#[cfg(test)]
thread_local! {
    /// How many blocks of files were looked at on this thread.
    pub(in crate::archive) static CHECKED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

struct Fragment {
    span: Span,
    stored: bool,
    /// The end of the last file in it. Nothing records the size of the block.
    size: u64,
}

pub(super) struct Files {
    data: Span,
    codec: Codec,
    page: u64,
    fragments: Vec<Fragment>,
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
        data: Span,
        codec: Codec,
        page: u64,
        fragments: &[u8],
    ) -> Result<Self, ArchiveError> {
        let mut files = Self {
            data,
            codec,
            page,
            fragments: Vec::new(),
        };
        ix.retain((fragments.len() / 16 * size_of::<Fragment>()) as u64)?;
        for rec in fragments.as_chunks::<16>().0 {
            let (n, stored) = parts(le32(rec, 8))?;
            if n > page {
                return Err(bad("invalid SquashFS fragment"));
            }
            files.fragments.push(Fragment {
                span: files.span(le64(rec, 0), n)?,
                stored,
                size: 0,
            });
        }
        Ok(files)
    }

    pub fn page(&self) -> u64 {
        self.page
    }

    fn span(&self, at: u64, n: u64) -> Result<Span, ArchiveError> {
        if at < HEADER {
            return Err(bad("SquashFS data overlaps the superblock"));
        }
        self.data.part(at, n)
    }

    /// Check a file, and note how much of its fragment it uses.
    pub fn register(&mut self, ix: &Index<'_>, file: &File<'_>) -> Result<(), ArchiveError> {
        #[cfg(test)]
        CHECKED.with(|count| count.set(count.get() + file.lengths.len() / 4));
        let mut at = file.start;
        let mut left = file.size;
        for (i, b) in file.lengths.as_chunks::<4>().0.iter().enumerate() {
            if i % 4096 == 0 {
                ix.check()?;
            }
            let word = le32(b, 0);
            let length = left.min(self.page);
            if word != 0 {
                let (n, stored) = parts(word)?;
                if n > self.page || (stored && n != length) {
                    return Err(bad("wrong SquashFS file block size"));
                }
                at = self.span(at, n)?.end();
            }
            left -= length;
        }
        if let Some((id, start)) = file.tail {
            let f = self
                .fragments
                .get_mut(id)
                .ok_or_else(|| bad("invalid SquashFS fragment reference"))?;
            let most = if f.stored { f.span.len } else { self.page };
            if start > most || left > most - start {
                return Err(bad("invalid SquashFS fragment bounds"));
            }
            f.size = f.size.max(start + left);
        } else if left != 0 {
            return Err(bad("incomplete SquashFS file"));
        }
        Ok(())
    }

    /// The same pieces for another name of a file.
    pub fn again(ix: &mut Index<'_>, pieces: &[Piece]) -> Result<Vec<Piece>, ArchiveError> {
        ix.with_scratch(size_of_val(pieces) as u64, |_| {
            let copy = pieces.iter().map(|piece| match piece {
                Piece::Zero(len) => Ok(Piece::Zero(*len)),
                Piece::Source(span) => Ok(Piece::Source(*span)),
                Piece::Packed(block) => Ok(Piece::Packed(*block)),
                _ => Err(bad("unexpected data in a SquashFS file")),
            });
            copy.collect()
        })
    }

    pub fn pieces(&self, ix: &mut Index<'_>, file: &File<'_>) -> Result<Vec<Piece>, ArchiveError> {
        let count = file.lengths.len() / 4 + usize::from(file.tail.is_some());
        // Charge before allocation, including when many names share an inode.
        ix.with_scratch((count * size_of::<Piece>()) as u64, |ix| {
            #[cfg(test)]
            CHECKED.with(|count| count.set(count.get() + file.lengths.len() / 4));
            let mut pieces = Vec::with_capacity(count);
            let mut at = file.start;
            let mut left = file.size;
            for (i, b) in file.lengths.as_chunks::<4>().0.iter().enumerate() {
                if i % 4096 == 0 {
                    ix.check()?;
                }
                let word = le32(b, 0);
                let length = left.min(self.page);
                if word == 0 {
                    if let Some(Piece::Zero(before)) = pieces.last_mut() {
                        *before += length;
                    } else {
                        pieces.push(Piece::Zero(length));
                    }
                } else {
                    let (n, stored) = parts(word)?;
                    let span = self.span(at, n)?;
                    at = span.end();
                    match pieces.last_mut() {
                        Some(Piece::Source(before)) if stored && before.end() == span.at => {
                            before.len += span.len;
                        }
                        _ if stored => pieces.push(Piece::Source(span)),
                        _ => {
                            let block = Block::coded(self.codec, span, length, 0, length)?;
                            pieces.push(Piece::Packed(block));
                        }
                    }
                }
                left -= length;
            }
            if let Some((id, start)) = file.tail.filter(|_| left != 0) {
                let f = &self.fragments[id];
                pieces.push(if f.stored {
                    Piece::Source(f.span.part(start, left)?)
                } else {
                    let block = Block::coded(self.codec, f.span, f.size, start, left)?;
                    Piece::Packed(block.up_to(self.page)?)
                });
            }
            Ok(pieces)
        })
    }
}
