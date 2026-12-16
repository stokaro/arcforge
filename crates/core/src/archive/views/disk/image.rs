//! A validated run map is shared by random access and export. Store an
//! end offset per run so a range read locates its starting block directly.
use super::super::super::source::{ImageOrigin, ReadSource, SourceIdentity, SourceLayer};
use super::super::index::Piece;
use super::{ArchiveError, FormatDetail, Index, Span, bad};
use std::sync::Arc;

#[derive(Debug)]
struct Run {
    end: u64,
    physical: Option<u64>,
}

#[derive(Debug)]
pub(in crate::archive::views) struct Mapping {
    runs: Vec<Run>,
    sector: Option<u64>,
    pub len: u64,
    pub stored: u64,
}

impl Mapping {
    pub fn retained(&self) -> u64 {
        (self.runs.capacity() * size_of::<Run>()) as u64
    }
    pub(super) fn new() -> Self {
        Self {
            runs: vec![],
            sector: None,
            len: 0,
            stored: 0,
        }
    }

    pub(super) fn with_sector(sector: u64) -> Self {
        Self {
            sector: Some(sector),
            ..Self::new()
        }
    }

    pub(super) fn data(&mut self, ix: &mut Index<'_>, area: Span) -> Result<(), ArchiveError> {
        self.push(ix, Some(area.at), area.len)
    }

    pub(super) fn hole(&mut self, ix: &mut Index<'_>, len: u64) -> Result<(), ArchiveError> {
        self.push(ix, None, len)
    }

    fn push(
        &mut self,
        ix: &mut Index<'_>,
        physical: Option<u64>,
        len: u64,
    ) -> Result<(), ArchiveError> {
        if len == 0 {
            return Ok(());
        }
        let end = self
            .len
            .checked_add(len)
            .ok_or_else(|| bad("logical size overflow"))?;
        if physical.is_some() {
            self.stored += len;
        }
        let last_start = self.runs.iter().rev().nth(1).map_or(0, |p| p.end);
        if let Some(last) = self.runs.last_mut()
            && match (last.physical, physical) {
                (None, None) => true,
                (Some(left), Some(right)) => left.checked_add(self.len - last_start) == Some(right),
                _ => false,
            }
        {
            last.end = end;
        } else {
            ix.retain((size_of::<Run>() * 2) as u64)?;
            self.runs.push(Run { end, physical });
        }
        self.len = end;
        Ok(())
    }

    pub(super) fn publish(
        self,
        ix: &mut Index<'_>,
        size: u64,
        variant: &str,
    ) -> Result<(), ArchiveError> {
        let sector = self.sector.unwrap_or(512);
        if self.len != size || size == 0 || !size.is_multiple_of(sector) {
            return Err(bad("invalid logical disk size"));
        }
        ix.fact("Disk format", variant);
        ix.fact("Logical bytes", size.to_string());
        ix.fact("Stored data bytes", self.stored.to_string());
        ix.add(
            "Logical disk.img".into(),
            b"",
            0,
            vec![Piece::Disk(Arc::new(self))],
            vec![
                FormatDetail::new("Disk format", variant.to_owned()),
                FormatDetail::new("Logical sectors", (size / sector).to_string()),
            ],
        )?;
        Ok(())
    }

    pub fn stored_bytes(&self, source: &dyn ReadSource, mut at: u64, len: u64) -> u64 {
        if len == 0 || at >= self.len {
            return 0;
        }
        let end = at.saturating_add(len).min(self.len);
        if at == 0 && end == self.len && source.image_origin().is_none() {
            return self.stored;
        }
        let first = self.runs.partition_point(|run| run.end <= at);
        let mut start = if first == 0 {
            0
        } else {
            self.runs[first - 1].end
        };
        let mut stored = 0;
        for run in &self.runs[first..] {
            let stop = run.end.min(end);
            if let Some(base) = run.physical {
                stored += source.stored_bytes(base + (at - start), stop - at);
            }
            if stop == end {
                break;
            }
            at = stop;
            start = stop;
        }
        stored
    }

    /// The second result counts backing bytes. A short physical read
    /// stays short so callers cannot confuse it with a sparse region.
    pub fn read(
        &self,
        source: &dyn ReadSource,
        at: u64,
        buf: &mut [u8],
    ) -> Result<(usize, u64), ArchiveError> {
        if at >= self.len || buf.is_empty() {
            return Ok((0, 0));
        }
        let i = self.runs.partition_point(|run| run.end <= at);
        let run = &self.runs[i];
        let start = if i == 0 { 0 } else { self.runs[i - 1].end };
        let n = (run.end - at).min(buf.len() as u64) as usize;
        let Some(base) = run.physical else {
            buf[..n].fill(0);
            return Ok((n, 0));
        };
        let pos = base
            .checked_add(at - start)
            .ok_or_else(|| bad("logical block position overflow"))?;
        let read = source.read_at(pos, &mut buf[..n])?;
        if read == 0 || read > n {
            return Err(bad("short or inconsistent virtual disk block"));
        }
        Ok((read, source.stored_bytes(pos, read as u64)))
    }

    pub fn source(
        self: &Arc<Self>,
        parent: Arc<dyn ReadSource>,
        identity: &SourceIdentity,
        origin: Arc<ImageOrigin>,
    ) -> Arc<dyn ReadSource> {
        Arc::new(Disk {
            map: Arc::clone(self),
            parent,
            origin,
            identity: identity.with(SourceLayer::LogicalDisk { length: self.len }),
        })
    }
}

#[derive(Debug)]
struct Disk {
    map: Arc<Mapping>,
    parent: Arc<dyn ReadSource>,
    identity: SourceIdentity,
    origin: Arc<ImageOrigin>,
}

impl ReadSource for Disk {
    fn logical_sector(&self) -> Option<u64> {
        self.map.sector
    }
    fn stored_bytes(&self, at: u64, len: u64) -> u64 {
        self.map.stored_bytes(self.parent.as_ref(), at, len)
    }
    fn len(&self) -> u64 {
        self.map.len
    }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> Result<usize, ArchiveError> {
        Ok(self.map.read(self.parent.as_ref(), at, buf)?.0)
    }
    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.parent.check_unchanged()
    }
    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }
    fn image_origin(&self) -> Option<&Arc<ImageOrigin>> {
        Some(&self.origin)
    }
}
