//! A validated run map is shared by random access and export. Store an
//! end offset per run so a range read locates its starting block directly.
//! A strided map reads a fixed part of each stored sector, such as the 2048
//! user bytes of a 2352-byte CD sector, and checks the whole sector first.
//! A map can also have compressed clusters, which are decoded as a whole.
use super::super::super::source::{ImageOrigin, ReadSource, SourceIdentity, SourceLayer};
use super::super::index::Piece;
use super::clusters::{Cache, Cluster};
use super::{ArchiveError, FormatDetail, Index, Span, bad};
use crate::archive::EntryId;
use std::sync::{Arc, Mutex, PoisonError};

/// Where the bytes of a run are.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// Nowhere: they are zeros.
    Hole,
    Stored(u64),
    /// In the data of a compressed cluster, from this byte on. A longer run
    /// goes on with the clusters behind it, which have the same size.
    Packed(u32, u32),
}

/// A large disk has millions of runs, so each takes 16 bytes.
#[derive(Debug)]
struct Run {
    end: u64,
    place: Short,
}

/// A [`Place`] in one number.
#[derive(Clone, Copy, Debug)]
struct Short(u64);

impl Short {
    const HOLE: u64 = u64::MAX;
    const PACKED: u64 = 1 << 63;

    fn new(place: Place) -> Result<Self, ArchiveError> {
        Ok(Self(match place {
            Place::Hole => Self::HOLE,
            Place::Stored(at) if at < Self::PACKED => at,
            Place::Packed(number, skip) if skip < 1 << 30 => {
                Self::PACKED | u64::from(skip) << 32 | u64::from(number)
            }
            _ => return Err(bad("logical block position overflow")),
        }))
    }
}

impl Run {
    fn place(&self) -> Place {
        match self.place.0 {
            Short::HOLE => Place::Hole,
            at if at < Short::PACKED => Place::Stored(at),
            packed => Place::Packed(packed as u32, (packed >> 32) as u32 & 0x7fff_ffff),
        }
    }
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
    clusters: Vec<Cluster>,
    /// Where the extents with compressed grains start on the disk. A grain
    /// counts its place from there or from the start of the disk.
    grains: Vec<u64>,
    cache: Mutex<Cache>,
    sector: Option<u64>,
    stride: Option<Stride>,
    /// The disc sector of the map's first sector, for a CD data track.
    disc: Option<(u64, Box<str>)>,
    /// Bytes that differ from the stored ones, in order and apart, each
    /// with its logical start.
    patches: Vec<(u64, Box<[u8]>)>,
    /// What the index counts for the runs and clusters.
    held: u64,
    pub len: u64,
    pub stored: u64,
}

impl Mapping {
    pub fn retained(&self) -> u64 {
        (self.runs.capacity() * size_of::<Run>()
            + self.clusters.capacity() * size_of::<Cluster>()
            + if self.clusters.is_empty() {
                0
            } else {
                Cache::MEMORY as usize
            }
            + self.disc.as_ref().map_or(0, |(_, name)| name.len())
            + self.patches.iter().map(Self::patch_size).sum::<usize>()) as u64
    }
    pub(super) fn new() -> Self {
        Self {
            runs: vec![],
            clusters: vec![],
            grains: vec![],
            cache: Mutex::default(),
            sector: None,
            stride: None,
            disc: None,
            patches: vec![],
            held: 0,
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
        self.push(ix, Place::Stored(area.at), area.len)
    }

    /// `len` bytes from the start of a compressed cluster.
    pub(super) fn packed(
        &mut self,
        ix: &mut Index<'_>,
        cluster: Cluster,
        len: u64,
    ) -> Result<(), ArchiveError> {
        self.part_of(ix, cluster, 0, len)
    }

    fn part_of(
        &mut self,
        ix: &mut Index<'_>,
        cluster: Cluster,
        skip: u32,
        len: u64,
    ) -> Result<(), ArchiveError> {
        if self.stride.is_some() || u64::from(skip) + len > cluster.size() {
            return Err(bad("invalid compressed cluster"));
        }
        if self.clusters.is_empty() {
            self.hold(ix, Cache::MEMORY)?;
        }
        self.hold(ix, 2 * size_of::<Cluster>() as u64)?;
        let number =
            u32::try_from(self.clusters.len()).map_err(|_| bad("too many compressed clusters"))?;
        self.clusters.push(cluster);
        self.push(ix, Place::Packed(number, skip), len)
    }

    /// A map for a disk that takes parts of the one `below`.
    pub(super) fn above(below: Option<&Self>) -> Self {
        Self {
            grains: below.map_or_else(Vec::new, |below| below.grains.clone()),
            ..Self::new()
        }
    }

    /// The compressed grains of another extent follow.
    pub(super) fn starts_grains(&mut self, ix: &mut Index<'_>) -> Result<(), ArchiveError> {
        self.hold(ix, 2 * size_of::<u64>() as u64)?;
        self.grains.push(self.len);
        Ok(())
    }

    fn hold(&mut self, ix: &mut Index<'_>, n: u64) -> Result<(), ArchiveError> {
        ix.retain(n)?;
        self.held += n;
        Ok(())
    }

    /// Where the bytes are, when all of them are stored in one piece.
    pub(super) fn single(&self) -> Option<Span> {
        match self.runs.as_slice() {
            [run] if self.stride.is_none() => match run.place() {
                Place::Stored(at) => Some(Span { at, len: self.len }),
                _ => None,
            },
            _ => None,
        }
    }

    /// Drop the map of a disk that another one was made from.
    pub(super) fn leave(self, ix: &mut Index<'_>) {
        ix.release(self.held);
    }

    /// The clusters that have the `len` bytes from byte `skip` of cluster
    /// `number` on, each with the first byte and the count in it.
    fn pieces(
        &self,
        number: u32,
        skip: u64,
        mut len: u64,
    ) -> impl Iterator<Item = (&Cluster, u64, u64)> {
        let size = self.clusters[number as usize].size();
        let first = number as usize + (skip / size) as usize;
        let mut skip = skip % size;
        self.clusters[first..].iter().map_while(move |cluster| {
            let part = len.min(size - skip);
            let piece = (cluster, skip, part);
            len -= part;
            skip = 0;
            (part != 0).then_some(piece)
        })
    }

    /// The compressed clusters in the order in which they were added.
    pub(super) fn clusters_mut(&mut self) -> &mut [Cluster] {
        &mut self.clusters
    }

    /// Count the stored bytes again, after a change of the clusters.
    pub(super) fn recount(&mut self) {
        let mut start = 0;
        self.stored = 0;
        for run in &self.runs {
            self.stored += match run.place() {
                Place::Hole => 0,
                Place::Stored(_) => run.end - start,
                Place::Packed(number, skip) => self
                    .pieces(number, skip.into(), run.end - start)
                    .map(|(cluster, _, len)| cluster.stored(len))
                    .sum(),
            };
            start = run.end;
        }
    }

    /// Repeat `len` bytes of `below` from `at` on. It is zeros behind its end.
    pub(super) fn copy(
        &mut self,
        ix: &mut Index<'_>,
        below: &Self,
        mut at: u64,
        len: u64,
    ) -> Result<(), ArchiveError> {
        let end = at
            .checked_add(len)
            .ok_or_else(|| bad("logical size overflow"))?;
        let mut i = below.runs.partition_point(|run| run.end <= at);
        while at < end {
            let Some(run) = below.runs.get(i) else {
                return self.hole(ix, end - at);
            };
            let start = if i == 0 { 0 } else { below.runs[i - 1].end };
            let (within, part) = (at - start, run.end.min(end) - at);
            match run.place() {
                Place::Hole => self.hole(ix, part)?,
                Place::Stored(from) => self.push(ix, Place::Stored(from + within), part)?,
                Place::Packed(number, skip) => {
                    for (cluster, skip, part) in
                        below.pieces(number, u64::from(skip) + within, part)
                    {
                        self.part_of(ix, *cluster, skip as u32, part)?;
                    }
                }
            }
            at += part;
            i += 1;
        }
        Ok(())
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
        self.push(ix, Place::Stored(at), len)
    }

    pub(super) fn hole(&mut self, ix: &mut Index<'_>, len: u64) -> Result<(), ArchiveError> {
        if self.stride.is_some() {
            return Err(bad("a hole in a strided map"));
        }
        self.push(ix, Place::Hole, len)
    }

    fn push(&mut self, ix: &mut Index<'_>, place: Place, len: u64) -> Result<(), ArchiveError> {
        if len == 0 {
            return Ok(());
        }
        let end = self
            .len
            .checked_add(len)
            .ok_or_else(|| bad("logical size overflow"))?;
        let stored = match place {
            Place::Hole => 0,
            Place::Stored(_) => self.physical(len)?,
            Place::Packed(number, _) => self.clusters[number as usize].stored(len),
        };
        self.stored = self
            .stored
            .checked_add(stored)
            .ok_or_else(|| bad("stored size overflow"))?;
        let last_start = self.runs.iter().rev().nth(1).map_or(0, |p| p.end);
        let last_len = self.physical(self.len - last_start)?;
        let goes_on = self
            .runs
            .last()
            .is_some_and(|last| match (last.place(), place) {
                (Place::Hole, Place::Hole) => true,
                (Place::Stored(left), Place::Stored(right)) => {
                    left.checked_add(last_len) == Some(right)
                }
                (Place::Packed(first, skip), Place::Packed(number, 0)) => {
                    let size = self.clusters[first as usize].size();
                    self.clusters[number as usize].size() == size
                        && u64::from(number - first) * size == u64::from(skip) + last_len
                }
                _ => false,
            });
        if goes_on && let Some(last) = self.runs.last_mut() {
            last.end = end;
        } else {
            self.hold(ix, 2 * size_of::<Run>() as u64)?;
            let place = Short::new(place)?;
            self.runs.push(Run { end, place });
        }
        self.len = end;
        Ok(())
    }

    /// How much more memory reading the map takes for a moment.
    pub fn workspace(&self) -> u64 {
        self.clusters
            .iter()
            .map(Cluster::workspace)
            .max()
            .unwrap_or(0)
    }

    pub(super) fn publish(
        self,
        ix: &mut Index<'_>,
        size: u64,
        variant: &str,
    ) -> Result<(), ArchiveError> {
        let sector = self.sector.unwrap_or(512);
        if self.len != size || !size.is_multiple_of(sector) {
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
            stored += match (run.place(), self.stride) {
                (Place::Hole, _) => 0,
                (Place::Packed(number, skip), _) => self
                    .pieces(number, u64::from(skip) + (at - start), stop - at)
                    .map(|(cluster, _, len)| cluster.stored(len))
                    .sum(),
                (Place::Stored(base), None) => source.stored_bytes(base + (at - start), stop - at),
                (Place::Stored(base), Some(s)) => {
                    let first = (at - start) / s.unit;
                    let last = (stop - start - 1) / s.unit;
                    source.stored_bytes(base + first * s.pitch, (last - first + 1) * s.pitch)
                }
            };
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
        let base = match run.place() {
            Place::Stored(base) => base,
            Place::Hole => {
                buf[..n].fill(0);
                return Ok(n);
            }
            Place::Packed(number, skip) => {
                let (cluster, from, n) = self
                    .pieces(number, u64::from(skip) + (at - start), n as u64)
                    .next()
                    .ok_or_else(|| bad("invalid compressed cluster"))?;
                let (from, n) = (from as usize, n as usize);
                let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
                let place = at - from as u64;
                let fits = |sector: u64| {
                    let grain = sector.checked_mul(512);
                    grain == Some(place)
                        || self.grains.iter().any(|start| {
                            start.checked_add(grain.unwrap_or(u64::MAX)) == Some(place)
                        })
                };
                let data = cache.data(cluster, fits, source, charged)?;
                let part = data
                    .get(from..from + n)
                    .ok_or_else(|| bad("a compressed cluster is shorter than its place"))?;
                buf[..n].copy_from_slice(part);
                return Ok(n);
            }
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

/// The disk that an image holds.
pub(super) struct Guest {
    pub map: Mapping,
    pub size: u64,
    pub variant: &'static str,
}

impl Guest {
    pub fn publish(self, ix: &mut Index<'_>) -> Result<(), ArchiveError> {
        self.map.publish(ix, self.size, self.variant)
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
