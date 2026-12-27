//! The data of files. Each sector on the volume has a checksum, which is
//! checked when the data is read, and another copy is used when it is wrong.
use super::super::super::super::source::{ImageOrigin, SourceIdentity, SourceLayer};
use super::super::super::index::{Piece, Span, bad, le16, le32, le64};
use super::super::decoder::Decoder;
use super::super::packed::Codec;
use super::map::Map;
use super::nodes::{Cache, Form, Item, Items, Key, Root, Stream, Trees};
use super::{ArchiveError, Index, ReadSource, Volume, volume::Id};
use crate::archive::{StreamTotals, derived::Output, lzo};
use std::sync::{Arc, Mutex, PoisonError};

const EXTENT: u8 = 0x6c;
const SUMS: (u64, u8) = (-10_i64 as u64, 0x80);
/// How much is read at a time.
const STEP: u64 = 128 << 10;
/// Compressed extents have at most 128 KiB, before and after.
const MOST_PACKED: u64 = 1 << 20;

/// What the files of an open volume use together.
#[derive(Debug)]
pub(super) struct Shared {
    pub map: Map,
    pub form: Form,
    /// The tree with the checksums of the data.
    pub sums: Option<Root>,
    pub cache: Mutex<Cache>,
}

impl Shared {
    /// What the cache takes while the volume is open.
    pub const MEMORY: u64 = 4 << 20;
}

#[derive(Clone, Copy, Debug)]
enum Place {
    /// An address on the volume.
    Logical(u64),
    /// In a node, which was checked already.
    Image(u64),
}

/// A run of bytes of a file.
#[derive(Clone, Copy, Debug)]
struct Extent {
    /// Where it is in the file.
    start: u64,
    len: u64,
    place: Place,
    packed: Option<Packed>,
}

/// The bytes are a part of a compressed extent.
#[derive(Clone, Copy, Debug)]
struct Packed {
    codec: Codec,
    stored: u32,
    decoded: u32,
    skip: u32,
}

impl Extent {
    fn end(&self) -> u64 {
        self.start + self.len
    }

    fn stored(&self) -> u64 {
        self.packed.map_or(self.len, |packed| packed.stored.into())
    }
}

/// The data of one file.
#[derive(Debug)]
pub(in crate::archive::views) struct Data {
    shared: Arc<Shared>,
    size: u64,
    /// In their order. What is between them is zeros.
    extents: Vec<Extent>,
    /// The volume keeps checksums for it.
    checked: bool,
}

/// The data of the file `id`.
pub(super) fn contents(
    ix: &mut Index<'_>,
    volume: &mut Volume,
    id: Id,
    (root, size, checked): (Root, u64, bool),
) -> Result<Vec<Piece>, ArchiveError> {
    let sector = volume.shared.form.sector;
    let mut items = Items::new(root, (id.inode, EXTENT, 0), (id.inode, EXTENT, u64::MAX));
    let mut extents: Vec<Extent> = Vec::new();
    let mut end = 0;
    while let Some(item) = items.next(&mut volume.trees(ix))?? {
        let (extent, after) = parse(&item, sector)?;
        if item.key.2 < end {
            return Err(bad("two parts of its data have the same place"));
        }
        end = after;
        // Space can be reserved behind the end.
        let extent = extent.filter(|extent| extent.start < size);
        let Some(mut extent) = extent else {
            continue;
        };
        extent.len = extent.len.min(size - extent.start);
        if let Some(last) = extents.last_mut()
            && last.end() == extent.start
            && last.packed.is_none()
            && extent.packed.is_none()
            && let (Place::Logical(left), Place::Logical(right)) = (last.place, extent.place)
            && left + last.len == right
        {
            last.len += extent.len;
            continue;
        }
        ix.retain(2 * size_of::<Extent>() as u64)?;
        extents.push(extent);
    }
    let zeros = |len| (len > 0).then_some(Piece::Zero(len));
    Ok(match extents.as_slice() {
        [] => zeros(size).into_iter().collect(),
        [
            Extent {
                place: Place::Image(at),
                packed: None,
                len,
                ..
            },
        ] => {
            let data = Piece::Source(Span { at: *at, len: *len });
            [Some(data), zeros(size - len)]
                .into_iter()
                .flatten()
                .collect()
        }
        _ => vec![Piece::Btrfs(Arc::new(Data {
            shared: Arc::clone(&volume.shared),
            size,
            extents,
            checked,
        }))],
    })
}

/// The extent that an item describes, unless it is a hole, and its end.
fn parse(item: &Item, sector: u64) -> Result<(Option<Extent>, u64), ArchiveError> {
    const HEADER: usize = 21;
    const INLINE: u8 = 0;
    const REGULAR: u8 = 1;
    const RESERVED: u8 = 2;
    let wrong = || bad("a part of its data has a wrong record");
    let b = item.bytes();
    if b.len() < HEADER {
        return Err(wrong());
    }
    let start = item.key.2;
    let decoded = le64(b, 8);
    let codec = match b[16] {
        0 => None,
        1 => Some(Codec::Zlib),
        2 => Some(Codec::Lzo),
        3 => Some(Codec::Zstd),
        other => {
            return Err(ArchiveError::Unsupported(format!(
                "Its data is compressed with method {other}, which ArcForge does not know."
            )));
        }
    };
    if b[17] != 0 || le16(b, 18) != 0 {
        return Err(ArchiveError::Unsupported(
            "Its data is encrypted or stored in another way that ArcForge does not know.".into(),
        ));
    }
    let packed = |stored: u64, skip: u64| {
        let Some(codec) = codec else {
            return Ok(None);
        };
        if stored == 0 || stored > MOST_PACKED || decoded > MOST_PACKED || skip > decoded {
            return Err(wrong());
        }
        Ok(Some(Packed {
            codec,
            stored: stored as u32,
            decoded: decoded as u32,
            skip: skip as u32,
        }))
    };
    if b[20] == INLINE {
        let stored = (b.len() - HEADER) as u64;
        if start != 0 || codec.is_none() && stored != decoded {
            return Err(wrong());
        }
        let extent = Extent {
            start,
            len: decoded,
            place: Place::Image(item.place() + HEADER as u64),
            packed: packed(stored, 0)?,
        };
        return Ok((
            Some(extent),
            decoded.checked_next_multiple_of(sector).ok_or_else(wrong)?,
        ));
    }
    if b.len() < HEADER + 32 {
        return Err(wrong());
    }
    let (at, stored) = (le64(b, 21), le64(b, 29));
    let (skip, len) = (le64(b, 37), le64(b, 45));
    let end = start.checked_add(len).ok_or_else(wrong)?;
    if len == 0 || [start, len, skip].iter().any(|n| !n.is_multiple_of(sector)) {
        return Err(wrong());
    }
    match b[20] {
        REGULAR if at == 0 => return Ok((None, end)),
        REGULAR => {}
        RESERVED => return Ok((None, end)),
        _ => return Err(wrong()),
    }
    let whole = if codec.is_some() { decoded } else { stored };
    if skip.checked_add(len).is_none_or(|end| end > whole)
        || ![at, stored].iter().all(|n| n.is_multiple_of(sector))
        || at.checked_add(stored).is_none()
    {
        return Err(wrong());
    }
    let packed = packed(stored, skip)?;
    let at = if packed.is_some() { at } else { at + skip };
    let extent = Extent {
        start,
        len,
        place: Place::Logical(at),
        packed,
    };
    Ok((Some(extent), end))
}

impl Data {
    pub fn codec(&self) -> Option<&'static str> {
        let mut packed = self.extents.iter().filter_map(|extent| extent.packed);
        packed.next().map(|packed| packed.codec.name())
    }

    pub fn len(&self) -> u64 {
        self.size
    }

    pub fn is_checked(&self) -> bool {
        self.checked
    }

    /// The bytes that are read for it.
    pub fn stored(&self) -> u64 {
        let stored = self.extents.iter().map(Extent::stored);
        stored.fold(0, u64::saturating_add)
    }

    pub fn retained(&self) -> u64 {
        (self.extents.capacity() * size_of::<Extent>()) as u64
    }

    pub fn memory(&self) -> u64 {
        let packed = self.extents.iter().filter_map(|extent| extent.packed);
        let packed = packed.map(|packed| {
            let decoded = u64::from(packed.decoded);
            packed.codec.workspace(decoded) + decoded + u64::from(packed.stored)
        });
        // The data, the checksums of one item, and the nodes on the way.
        packed.max().unwrap_or(STEP) + 6 * self.shared.form.size
    }

    pub fn copy(
        &self,
        source: &dyn ReadSource,
        totals: &mut StreamTotals,
        out: &mut Output<'_>,
    ) -> Result<(), ArchiveError> {
        let mut state = State::default();
        let mut buffer = vec![0; 32768];
        let mut at = 0;
        while at < self.size {
            out.check()?;
            let n = state.read(self, source, at, &mut buffer, &mut totals.bytes_read)?;
            out.send(&buffer[..n], totals.bytes_discarded)?;
            at += n as u64;
        }
        Ok(())
    }

    /// The file as something that opens.
    pub fn source(
        self: &Arc<Self>,
        parent: &Arc<dyn ReadSource>,
        identity: &SourceIdentity,
        origin: Arc<ImageOrigin>,
    ) -> Arc<dyn ReadSource> {
        Arc::new(File {
            data: Arc::clone(self),
            parent: Arc::clone(parent),
            identity: identity.with(SourceLayer::LogicalDisk { length: self.size }),
            origin,
            state: Mutex::default(),
        })
    }
}

/// What a reader of one file keeps.
#[derive(Debug, Default)]
struct State {
    /// The bytes of the file that were read last, and where they start.
    start: u64,
    bytes: Vec<u8>,
    packed: Vec<u8>,
    decoder: Decoder,
    sums: Sums,
}

/// The checksums of one item, from the sector at `start` on.
#[derive(Debug, Default)]
struct Sums {
    start: u64,
    bytes: Vec<u8>,
}

impl State {
    fn read(
        &mut self,
        data: &Data,
        source: &dyn ReadSource,
        at: u64,
        buffer: &mut [u8],
        charged: &mut u64,
    ) -> Result<usize, ArchiveError> {
        if at >= data.size || buffer.is_empty() {
            return Ok(0);
        }
        let most = (buffer.len() as u64).min(data.size - at);
        let within = |state: &Self| {
            let within = at.checked_sub(state.start)?;
            (within < state.bytes.len() as u64).then_some(within as usize)
        };
        if within(self).is_none() {
            let n = data.extents.partition_point(|extent| extent.end() <= at);
            let extent = data.extents.get(n);
            let Some(extent) = extent.filter(|extent| extent.start <= at) else {
                let end = extent.map_or(data.size, |extent| extent.start);
                let len = most.min(end - at) as usize;
                buffer[..len].fill(0);
                return Ok(len);
            };
            // Nothing is left of a part that turns out to be damaged.
            let mut bytes = std::mem::take(&mut self.bytes);
            let mut stream = Stream { source, charged };
            self.start = self.extent(data, &mut stream, extent, at, &mut bytes)?;
            self.bytes = bytes;
        }
        let from = within(self).ok_or_else(|| bad("a part of its data is too short"))?;
        let len = (self.bytes.len() - from).min(most as usize);
        buffer[..len].copy_from_slice(&self.bytes[from..from + len]);
        Ok(len)
    }

    /// Read the part of `extent` around the byte `at` of the file. The result
    /// is where it starts.
    fn extent(
        &mut self,
        data: &Data,
        stream: &mut Stream<'_>,
        extent: &Extent,
        at: u64,
        bytes: &mut Vec<u8>,
    ) -> Result<u64, ArchiveError> {
        let sector = data.shared.form.sector;
        let Some(packed) = extent.packed else {
            let from = (at - extent.start) / STEP * STEP;
            let len = STEP.min(extent.len - from);
            // A checksum is for a whole sector.
            bytes.resize(len.next_multiple_of(sector) as usize, 0);
            self.load(data, stream, extent.place, from, bytes)?;
            bytes.truncate(len as usize);
            return Ok(extent.start + from);
        };
        let mut stored = std::mem::take(&mut self.packed);
        stored.resize(packed.stored as usize, 0);
        self.load(data, stream, extent.place, 0, &mut stored)?;
        let sector = sector as usize;
        let most = (packed.decoded as usize).next_multiple_of(sector);
        match packed.codec {
            Codec::Lzo => lzo(&stored, bytes, most, sector)?,
            codec => {
                self.decoder.decode(codec, &stored, bytes, most)?;
            }
        }
        self.packed = stored;
        let skip = packed.skip as usize;
        let end = skip + extent.len as usize;
        // Some programs compress the end of a file without the zeros behind it.
        if bytes.len().next_multiple_of(sector) < end {
            return Err(bad("a compressed part of its data is too short"));
        }
        bytes.resize(end, 0);
        bytes.drain(..skip);
        Ok(extent.start)
    }

    /// Fill `bytes` from the byte `from` of `place` on.
    fn load(
        &mut self,
        data: &Data,
        stream: &mut Stream<'_>,
        place: Place,
        from: u64,
        bytes: &mut [u8],
    ) -> Result<(), ArchiveError> {
        let at = match place {
            Place::Image(at) => return stream.fill(at + from, bytes),
            Place::Logical(at) => at + from,
        };
        let mut done = 0;
        while done < bytes.len() {
            let at = at + done as u64;
            let place = data.shared.map.locate(at)?;
            let len = place.len.min((bytes.len() - done) as u64) as usize;
            let part = &mut bytes[done..done + len];
            let (first, others) = place.copies.split_first().ok_or_else(|| place.missing())?;
            stream.fill(*first, part)?;
            if data.checked {
                self.check(data, stream, at, others, part)?;
            }
            done += len;
        }
        Ok(())
    }

    /// Check the sectors of `part`, which is at the address `at`. A wrong one
    /// is read again from one of the `others`.
    fn check(
        &mut self,
        data: &Data,
        stream: &mut Stream<'_>,
        at: u64,
        others: &[u64],
        part: &mut [u8],
    ) -> Result<(), ArchiveError> {
        let Form { sector, sums, .. } = data.shared.form;
        for (n, bytes) in part.chunks_mut(sector as usize).enumerate() {
            let within = n as u64 * sector;
            let stored = self.sums.get(&data.shared, stream, at + within)?;
            let mut others = others.iter();
            while !sums.matches(bytes, stored) {
                let other = others.next().ok_or_else(|| {
                    bad("the checksum of a part of its data is wrong, and there is no good copy")
                })?;
                stream.fill(other + within, bytes)?;
            }
        }
        Ok(())
    }
}

impl Sums {
    /// The checksum of the sector at the address `at`.
    fn get(
        &mut self,
        shared: &Shared,
        stream: &mut Stream<'_>,
        at: u64,
    ) -> Result<&[u8], ArchiveError> {
        let Form { sector, sums, .. } = shared.form;
        let place = |own: &Self| {
            let number = at.checked_sub(own.start)? / sector;
            let from = usize::try_from(number).ok()?.checked_mul(sums.len())?;
            let to = from.checked_add(sums.len())?;
            (to <= own.bytes.len()).then_some(from..to)
        };
        if place(self).is_none() {
            let missing = || bad("the volume has no checksum for a part of its data");
            let root = shared.sums.ok_or_else(missing)?;
            let mut cache = shared.cache.lock().unwrap_or_else(PoisonError::into_inner);
            let mut trees = Trees {
                map: &shared.map,
                form: &shared.form,
                cache: &mut cache,
                input: stream,
            };
            let (object, kind) = SUMS;
            let item = trees.last(root, (object, kind, at))?;
            let item = item.filter(|item: &Item| {
                let (o, k, _): Key = item.key;
                (o, k) == SUMS
            });
            let item = item.ok_or_else(missing)?;
            self.start = item.key.2;
            self.bytes.clear();
            self.bytes.extend_from_slice(item.bytes());
        }
        let place =
            place(self).ok_or_else(|| bad("the volume has no checksum for a part of its data"))?;
        Ok(&self.bytes[place])
    }
}

/// Decode LZO data as Btrfs stores it. The length of all is in front, then each
/// sector follows with a length of its own, which never crosses the end of a
/// sector of the stored data.
fn lzo(stored: &[u8], out: &mut Vec<u8>, most: usize, sector: usize) -> Result<(), ArchiveError> {
    const LENGTH: usize = 4;
    let damaged = || bad("damaged LZO block");
    let len = |at: usize| {
        let bytes = stored.get(at..at + LENGTH).ok_or_else(damaged)?;
        Ok::<_, ArchiveError>(le32(bytes, 0) as usize)
    };
    let whole = len(0)?;
    if whole > stored.len() {
        return Err(damaged());
    }
    out.clear();
    let mut at = LENGTH;
    while at < whole && out.len() < most {
        let left = sector - at % sector;
        if left < LENGTH {
            at += left;
        }
        let part = len(at)?;
        at += LENGTH;
        let part = stored.get(at..at + part).ok_or_else(damaged)?;
        at += part.len();
        let start = out.len();
        out.resize(start + sector, 0);
        let (_, decoded) = lzo::decode(part, &mut out[start..]).map_err(|_| damaged())?;
        out.truncate(start + decoded);
    }
    Ok(())
}

/// A file of the volume as a source of its own.
#[derive(Debug)]
struct File {
    data: Arc<Data>,
    parent: Arc<dyn ReadSource>,
    identity: SourceIdentity,
    origin: Arc<ImageOrigin>,
    state: Mutex<State>,
}

impl ReadSource for File {
    fn set_files(&self) -> Vec<std::path::PathBuf> {
        self.parent.set_files()
    }
    fn stored_bytes(&self, at: u64, len: u64) -> u64 {
        let end = at.saturating_add(len);
        let extents = &self.data.extents;
        let first = extents.partition_point(|extent| extent.end() <= at);
        let inside = extents[first..].iter().take_while(|e| e.start < end);
        let stored = inside.map(|extent| match extent.packed {
            Some(packed) => packed.stored.into(),
            None => extent.end().min(end) - extent.start.max(at),
        });
        stored.fold(0, u64::saturating_add)
    }
    fn len(&self) -> u64 {
        self.data.size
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
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.read(&self.data, self.parent.as_ref(), at, buf, charged)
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
