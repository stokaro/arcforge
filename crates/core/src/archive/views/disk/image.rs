//! A validated run map is shared by random access and export. Store an
//! end offset per run so a range read locates its starting block directly.
//! A strided map reads a fixed part of each stored sector, such as the 2048
//! user bytes of a 2352-byte CD sector, and checks the whole sector first.
use super::super::super::source::{ImageOrigin, ReadSource, SourceIdentity, SourceLayer};
use super::super::index::Piece;
use super::{ArchiveError, FormatDetail, Index, Span, bad};
use crate::archive::EntryId;
use std::sync::Arc;

#[derive(Debug)]
struct Run {
    end: u64,
    physical: Option<u64>,
}

/// The longest stored sector a strided map reads at once.
pub(in crate::archive::views) const MAX_PITCH: u64 = 2448;

/// Stored sectors of `pitch` bytes, each holding `unit` logical bytes at
/// `offset`. `check` sees each whole stored sector, with its index from the
/// start of the map and `seed`, before any of its bytes are returned.
#[derive(Clone, Copy, Debug)]
pub(in crate::archive::views) struct Stride {
    pub pitch: u64,
    pub offset: u64,
    pub unit: u64,
    pub seed: u32,
    pub check: fn(&[u8], u64, u32) -> Result<(), ArchiveError>,
}

#[derive(Debug)]
pub(in crate::archive::views) struct Mapping {
    runs: Vec<Run>,
    sector: Option<u64>,
    stride: Option<Stride>,
    /// The disc sector of the map's first sector, for a CD data track.
    disc: Option<(u64, Box<str>)>,
    /// Bytes that differ from the stored ones, in order and apart, each
    /// with its logical start.
    patches: Vec<(u64, Box<[u8]>)>,
    pub len: u64,
    pub stored: u64,
}

impl Mapping {
    pub fn retained(&self) -> u64 {
        (self.runs.capacity() * size_of::<Run>()
            + self.disc.as_ref().map_or(0, |(_, name)| name.len())
            + self.patches.iter().map(Self::patch_size).sum::<usize>()) as u64
    }
    pub(super) fn new() -> Self {
        Self {
            runs: vec![],
            sector: None,
            stride: None,
            disc: None,
            patches: vec![],
            len: 0,
            stored: 0,
        }
    }

    fn patch_size((_, bytes): &(u64, Box<[u8]>)) -> usize {
        size_of::<(u64, Box<[u8]>)>() + bytes.len()
    }

    /// Read `bytes` at `at` in place of the stored ones, after every patch
    /// so far.
    pub(super) fn patch(
        &mut self,
        ix: &mut Index<'_>,
        at: u64,
        bytes: &[u8],
    ) -> Result<(), ArchiveError> {
        let after = self
            .patches
            .last()
            .map_or(0, |(start, bytes)| start + bytes.len() as u64);
        if at < after || bytes.is_empty() || self.len.checked_sub(at) < Some(bytes.len() as u64) {
            return Err(bad("invalid change to a disk image"));
        }
        let patch = (at, Box::from(bytes));
        ix.retain(Self::patch_size(&patch) as u64)?;
        self.patches.push(patch);
        Ok(())
    }

    /// A map of whole stored sectors. Every data run must hold whole
    /// units, and holes are not allowed.
    pub(super) fn strided(stride: Stride) -> Result<Self, ArchiveError> {
        if stride.unit == 0
            || stride.pitch > MAX_PITCH
            || stride
                .offset
                .checked_add(stride.unit)
                .is_none_or(|end| end > stride.pitch)
        {
            return Err(bad("invalid sector layout"));
        }
        Ok(Self {
            sector: Some(stride.unit),
            stride: Some(stride),
            ..Self::new()
        })
    }

    /// Record that the map's first sector is sector `lba` of a disc.
    pub(super) fn on_disc(&mut self, lba: u64, name: &str) {
        self.disc = Some((lba, name.into()));
    }

    /// The stored bytes behind `len` logical bytes of one run.
    fn physical(&self, len: u64) -> Result<u64, ArchiveError> {
        match self.stride {
            None => Ok(len),
            Some(s) if len.is_multiple_of(s.unit) => (len / s.unit)
                .checked_mul(s.pitch)
                .ok_or_else(|| bad("stored size overflow")),
            Some(_) => Err(bad("partial stored sector")),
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

    /// `count` stored sectors of a strided map, the first at `at`.
    pub(super) fn sectors(
        &mut self,
        ix: &mut Index<'_>,
        at: u64,
        count: u64,
    ) -> Result<(), ArchiveError> {
        let unit = self
            .stride
            .ok_or_else(|| bad("sectors in a plain map"))?
            .unit;
        let len = count
            .checked_mul(unit)
            .ok_or_else(|| bad("logical size overflow"))?;
        self.push(ix, Some(at), len)
    }

    pub(super) fn hole(&mut self, ix: &mut Index<'_>, len: u64) -> Result<(), ArchiveError> {
        if self.stride.is_some() {
            return Err(bad("a hole in a strided map"));
        }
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
            self.stored = self
                .stored
                .checked_add(self.physical(len)?)
                .ok_or_else(|| bad("stored size overflow"))?;
        }
        let last_start = self.runs.iter().rev().nth(1).map_or(0, |p| p.end);
        let last_len = self.physical(self.len - last_start)?;
        if let Some(last) = self.runs.last_mut()
            && match (last.physical, physical) {
                (None, None) => true,
                (Some(left), Some(right)) => left.checked_add(last_len) == Some(right),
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
                stored += match self.stride {
                    None => source.stored_bytes(base + (at - start), stop - at),
                    Some(s) => {
                        let first = (at - start) / s.unit;
                        let last = (stop - start - 1) / s.unit;
                        source.stored_bytes(base + first * s.pitch, (last - first + 1) * s.pitch)
                    }
                };
            }
            if stop == end {
                break;
            }
            at = stop;
            start = stop;
        }
        stored
    }

    /// Count backing reads before checking a sector. A short physical read
    /// stays short so callers cannot confuse it with a sparse region.
    pub fn read(
        &self,
        source: &dyn ReadSource,
        at: u64,
        buf: &mut [u8],
        charged: &mut u64,
    ) -> Result<usize, ArchiveError> {
        if at >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let i = self.runs.partition_point(|run| run.end <= at);
        let run = &self.runs[i];
        let start = if i == 0 { 0 } else { self.runs[i - 1].end };
        let mut n = (run.end - at).min(buf.len() as u64) as usize;
        let next = self
            .patches
            .partition_point(|(start, bytes)| start + bytes.len() as u64 <= at);
        if let Some((start, bytes)) = self.patches.get(next) {
            if let Some(from) = at.checked_sub(*start) {
                let bytes = &bytes[from as usize..];
                let n = bytes.len().min(buf.len());
                buf[..n].copy_from_slice(&bytes[..n]);
                return Ok(n);
            }
            n = n.min((start - at) as usize);
        }
        let Some(base) = run.physical else {
            buf[..n].fill(0);
            return Ok(n);
        };
        if let Some(s) = self.stride {
            let index = (at - start) / s.unit;
            let within = (at - start) % s.unit;
            let n = n.min((s.unit - within) as usize);
            let pos = index
                .checked_mul(s.pitch)
                .and_then(|o| base.checked_add(o))
                .ok_or_else(|| bad("stored sector position overflow"))?;
            let mut sector = [0; MAX_PITCH as usize];
            let sector = &mut sector[..s.pitch as usize];
            let mut filled = 0;
            while filled < sector.len() {
                let read =
                    source.read_counted(pos + filled as u64, &mut sector[filled..], charged)?;
                if read == 0 || read > sector.len() - filled {
                    return Err(bad("short stored sector"));
                }
                filled += read;
            }
            (s.check)(sector, at / s.unit, s.seed)?;
            let from = (s.offset + within) as usize;
            buf[..n].copy_from_slice(&sector[from..from + n]);
            return Ok(n);
        }
        let pos = base
            .checked_add(at - start)
            .ok_or_else(|| bad("logical block position overflow"))?;
        let read = source.read_counted(pos, &mut buf[..n], charged)?;
        if read == 0 || read > n {
            return Err(bad("short or inconsistent virtual disk block"));
        }
        Ok(read)
    }

    pub fn source(
        self: &Arc<Self>,
        parent: Arc<dyn ReadSource>,
        identity: &SourceIdentity,
        origin: Arc<ImageOrigin>,
    ) -> Arc<dyn ReadSource> {
        self.track_source(parent, identity, origin, std::iter::empty())
    }

    pub fn track_source<'a>(
        self: &Arc<Self>,
        parent: Arc<dyn ReadSource>,
        identity: &SourceIdentity,
        origin: Arc<ImageOrigin>,
        tracks: impl Iterator<Item = (EntryId, &'a Arc<Self>)>,
    ) -> Arc<dyn ReadSource> {
        let data = if self.disc.is_some() && self.sector == Some(super::disc::USER) {
            // The input identity ends at the selected entry. Other data
            // tracks are siblings of that entry, not slices of it.
            tracks
                .filter_map(|(id, m)| {
                    let (_, path) = m.disc.as_ref()?;
                    let mut sibling = identity.clone();
                    let SourceLayer::Entry { entry_id, name, .. } = sibling.layers.last_mut()?
                    else {
                        return None;
                    };
                    *entry_id = id;
                    *name = path.to_string();
                    Some(m.source(Arc::clone(&parent), &sibling, Arc::clone(&origin)))
                })
                .collect()
        } else {
            Vec::new()
        };
        Arc::new(Disk {
            data,
            map: Arc::clone(self),
            parent,
            origin,
            identity: identity.with(SourceLayer::LogicalDisk { length: self.len }),
        })
    }
}

#[derive(Debug)]
struct Disk {
    data: Vec<Arc<dyn ReadSource>>,
    map: Arc<Mapping>,
    parent: Arc<dyn ReadSource>,
    identity: SourceIdentity,
    origin: Arc<ImageOrigin>,
}

impl ReadSource for Disk {
    fn logical_sector(&self) -> Option<u64> {
        self.map.sector
    }
    fn disc_sector(&self) -> Option<u64> {
        self.map.disc.as_ref().map(|(lba, _)| *lba)
    }
    fn disc_tracks(&self) -> Vec<Arc<dyn ReadSource>> {
        self.data.clone()
    }
    fn set_files(&self) -> Vec<std::path::PathBuf> {
        self.parent.set_files()
    }
    fn stored_bytes(&self, at: u64, len: u64) -> u64 {
        self.map.stored_bytes(self.parent.as_ref(), at, len)
    }
    fn len(&self) -> u64 {
        self.map.len
    }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> Result<usize, ArchiveError> {
        self.read_counted(at, buf, &mut 0)
    }
    fn read_counted(
        &self,
        at: u64,
        buf: &mut [u8],
        charged: &mut u64,
    ) -> Result<usize, ArchiveError> {
        self.map.read(self.parent.as_ref(), at, buf, charged)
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
