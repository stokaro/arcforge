//! Decode VCN-to-LCN mapping pairs once. Only an initialized, backed
//! part of a run ever becomes an input span.
use super::{ArchiveError, Index, Piece, Shape, Span, bad, le16, le64};

#[derive(Debug)]
pub(super) enum Data {
    Inline(Vec<u8>),
    Mapped(Runs),
}

impl Data {
    pub fn inline(&self) -> Result<&[u8], ArchiveError> {
        match self {
            Self::Inline(v) => Ok(v),
            _ => Err(bad("expected a resident NTFS attribute")),
        }
    }
    pub fn runs(&self) -> Result<&Runs, ArchiveError> {
        match self {
            Self::Mapped(r) => Ok(r),
            _ => Err(bad("expected a nonresident NTFS attribute")),
        }
    }
    pub fn bitmap(&self, ix: &mut Index<'_>, bits: u64) -> Result<Vec<u8>, ArchiveError> {
        let len = bits.div_ceil(8);
        let size = match self {
            Self::Inline(v) => v.len() as u64,
            Self::Mapped(r) => r.size,
        };
        if size < len {
            return Err(bad("invalid NTFS bitmap size"));
        }
        ix.retain(len)?;
        match self {
            Self::Inline(data) => Ok(data[..len as usize].to_vec()),
            Self::Mapped(map) => map.read(ix, 0, len),
        }
    }
    pub fn parts(self) -> Vec<Piece> {
        match self {
            Self::Inline(data) => vec![Piece::Ready(data)],
            Self::Mapped(r) => r.parts(),
        }
    }
}

#[derive(Debug)]
pub(super) struct Runs {
    pub size: u64,
    valid: u64,
    runs: Vec<Run>,
}
#[derive(Debug)]
struct Run {
    logical: Span,
    source: Option<Span>,
}

impl Runs {
    pub fn decode(
        ix: &mut Index<'_>,
        shape: &Shape,
        attr: &[u8],
        holes: bool,
    ) -> Result<Self, ArchiveError> {
        let mut at = le16(attr, 32) as usize;
        let size = le64(attr, 48);
        let valid = le64(attr, 56);
        let allocated = le64(attr, 40);
        let sparse = le16(attr, 12) & 0x8000 != 0;
        if le64(attr, 16) != 0 {
            return Err(ArchiveError::Unsupported(
                "NTFS attribute lists with multiple extents are unsupported.".into(),
            ));
        }
        if valid > size || size > allocated {
            return Err(bad("invalid NTFS initialized length"));
        }
        // A truncated file can keep a nonresident attribute. With
        // zero clusters its signed highest VCN is -1.
        let last = (allocated / shape.unit).checked_sub(1).unwrap_or(u64::MAX);
        if !allocated.is_multiple_of(shape.unit) || le64(attr, 24) != last {
            return Err(bad("invalid NTFS run coverage"));
        }
        if attr[34] != 0 && !(sparse && attr[34] == 4) {
            return Err(bad("invalid NTFS compression unit"));
        }
        let mut runs = Vec::new();
        let mut physical = 0u64;
        let mut logical = 0u64;
        let mut backed = 0u64;
        let malformed = || bad("invalid NTFS run list");
        loop {
            ix.check()?;
            let spec = *attr.get(at).ok_or_else(malformed)?;
            if spec == 0 {
                break;
            }
            at += 1;
            let width = usize::from(spec & 15);
            let delta = usize::from(spec >> 4);
            if !(1..=8).contains(&width) || delta > 8 || at + width + delta > attr.len() {
                return Err(malformed());
            }
            let mut field = [0; 8];
            field[..width].copy_from_slice(&attr[at..at + width]);
            at += width;
            let count = u64::from_le_bytes(field);
            if count == 0 || count > (allocated - logical) / shape.unit {
                return Err(malformed());
            }
            let len = count * shape.unit;
            let source = if delta == 0 {
                if !holes {
                    return Err(bad("hole in an ordinary NTFS run list"));
                }
                None
            } else {
                let sign = if attr[at + delta - 1] & 128 == 0 {
                    0
                } else {
                    0xff
                };
                let mut offset = [sign; 8];
                offset[..delta].copy_from_slice(&attr[at..at + delta]);
                at += delta;
                physical = physical
                    .checked_add_signed(i64::from_le_bytes(offset))
                    .ok_or_else(malformed)?;
                let start = physical.checked_mul(shape.unit).ok_or_else(malformed)?;
                backed += len;
                Some(shape.heap.part(start, len)?)
            };
            ix.retain(2 * size_of::<Run>() as u64)?;
            runs.push(Run {
                logical: Span { at: logical, len },
                source,
            });
            logical += len;
        }
        if logical != allocated || sparse && le64(attr, 64) != backed {
            return Err(bad("NTFS run list and allocated size disagree"));
        }
        Ok(Self { size, valid, runs })
    }

    pub fn sources(&self) -> impl Iterator<Item = Span> + '_ {
        self.runs.iter().filter_map(|r| r.source)
    }
    pub fn offset(&self, pos: u64) -> Result<u64, ArchiveError> {
        let i = self.runs.partition_point(|r| r.logical.end() <= pos);
        let run = self
            .runs
            .get(i)
            .ok_or_else(|| bad("invalid NTFS run offset"))?;
        let src = run.source.ok_or_else(|| bad("sparse NTFS metadata"))?;
        Ok(src.at + (pos - run.logical.at))
    }

    /// The small bootstrapping records and directory blocks may span
    /// several runs. They may never refer to sparse or unwritten bytes.
    pub fn read(&self, ix: &mut Index<'_>, pos: u64, len: u64) -> Result<Vec<u8>, ArchiveError> {
        let end = Span::whole(self.valid).part(pos, len)?.end();
        if len > ix.remaining_metadata() {
            return Err(ArchiveError::LimitExceeded("NTFS metadata read".into()));
        }
        let too_large = || ArchiveError::LimitExceeded("NTFS metadata allocation".into());
        let mut out = Vec::new();
        out.try_reserve_exact(usize::try_from(len).map_err(|_| too_large())?)
            .map_err(|_| too_large())?;
        let mut cursor = pos;
        let start = self.runs.partition_point(|r| r.logical.end() <= pos);
        for run in &self.runs[start..] {
            if cursor == end {
                break;
            }
            let src = run.source.ok_or_else(|| bad("sparse NTFS metadata"))?;
            while cursor < run.logical.end().min(end) {
                let n = (run.logical.end().min(end) - cursor).min(32768);
                out.extend_from_slice(&ix.read(src.part(cursor - run.logical.at, n)?)?);
                cursor += n;
            }
        }
        if cursor != end {
            return Err(bad("incomplete NTFS metadata run"));
        }
        Ok(out)
    }
    fn parts(self) -> Vec<Piece> {
        let mut parts = Vec::new();
        for run in self.runs {
            if run.logical.at >= self.valid {
                break;
            }
            let len = run.logical.len.min(self.valid - run.logical.at);
            parts.push(match run.source {
                Some(s) => Piece::Source(Span { at: s.at, len }),
                None => Piece::Zero(len),
            });
        }
        if self.size > self.valid {
            parts.push(Piece::Zero(self.size - self.valid))
        }
        parts
    }
}
