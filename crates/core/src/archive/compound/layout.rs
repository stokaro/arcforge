//! Sector allocation in Microsoft Compound File Binary files (MS-CFB §2).
//! Directory and allocation sectors are read at open. Stream bytes remain
//! in the original file, including the mini streams in the root storage.
use std::sync::Arc;
use std::time::Instant;

use sha2::{Digest, Sha256};

use super::super::source::{HostFile, ReadMeter, ReadSource};
use super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, DecoderMemory, OpenPhase, OpenProgress,
    OpenProgressSink,
};
use super::directory::{Directory, Member};

pub(super) const SIGNATURE: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";
pub(super) const FREE: u32 = u32::MAX;
const END: u32 = FREE - 1;
const FAT: u32 = FREE - 2;
const DIFAT: u32 = FREE - 3;
const MAX_SECTOR: u32 = 0xffff_fffa;
const MINI: u64 = 64;
const CUTOFF: u64 = 4096;

pub(super) fn bad(reason: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("Invalid compound file: {reason}"))
}

pub(super) fn short(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

pub(super) fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("fixed CFB field"))
}

#[derive(Debug)]
pub(super) struct Document {
    pub source: Arc<HostFile>,
    pub version: u16,
    pub root_class: [u8; 16],
    pub members: Vec<Member>,
    pub revision: String,
    pub read: u64,
}

/// Logical byte offsets refer to the unpadded stream. Coalescing adjacent
/// sectors keeps even a large, contiguous stream a single positional read.
#[derive(Debug, Default, Clone)]
pub(super) struct Stream {
    pub len: u64,
    runs: Vec<Run>,
}

#[derive(Debug, Clone)]
struct Run {
    logical: u64,
    physical: u64,
}

/// Charge the tables and the retained extent vectors together. Reserve at
/// known sizes for tables and grow geometrically only for disjoint runs.
struct IndexMemory {
    policy: DecoderMemory,
    bytes: u64,
}

impl IndexMemory {
    fn reserve<T>(&mut self, data: &mut Vec<T>, target: usize) -> Result<(), ArchiveError> {
        let capacity = data.capacity();
        if target <= capacity {
            return Ok(());
        }
        let needed = |count: usize| {
            self.bytes
                .saturating_add(((count - capacity) as u64).saturating_mul(size_of::<T>() as u64))
        };
        self.policy.check(needed(target))?;
        data.try_reserve_exact(target - data.len())
            .map_err(|_| ArchiveError::LimitExceeded("compound index allocation".into()))?;
        self.policy.check(needed(data.capacity()))?;
        self.bytes = needed(data.capacity());
        Ok(())
    }
}

impl Stream {
    pub(super) fn read_at(
        &self,
        source: &HostFile,
        offset: u64,
        buffer: &mut [u8],
    ) -> Result<usize, ArchiveError> {
        if offset >= self.len || buffer.is_empty() {
            return Ok(0);
        }
        let (at, left) = self.extent(offset)?;
        let n = left.min(buffer.len() as u64) as usize;
        source.read_at(at, &mut buffer[..n])
    }

    pub(super) fn index_bytes(&self) -> u64 {
        size_of_val(&self.runs[..]) as u64
    }

    fn append(
        &mut self,
        offset: u64,
        count: u64,
        memory: &mut IndexMemory,
    ) -> Result<(), ArchiveError> {
        if self
            .runs
            .last()
            .is_none_or(|run| run.physical + (self.len - run.logical) != offset)
        {
            let count = self.runs.len();
            if count == self.runs.capacity() {
                memory.reserve(&mut self.runs, count.saturating_mul(2).max(1))?;
            }
            self.runs.push(Run {
                logical: self.len,
                physical: offset,
            });
        }
        self.len += count;
        Ok(())
    }

    /// The caller can never cross from the last byte to neighboring data
    /// in a shared sector. A mini sector never straddles a normal sector.
    pub(super) fn extent(&self, offset: u64) -> Result<(u64, u64), ArchiveError> {
        if offset >= self.len {
            return Err(bad("stream offset is past the end"));
        }
        let next = self.runs.partition_point(|run| run.logical <= offset);
        let run = &self.runs[next - 1];
        let end = self.runs.get(next).map_or(self.len, |r| r.logical);
        Ok((run.physical + (offset - run.logical), end - offset))
    }
}

struct Header {
    version: u16,
    sector: usize,
    count: u32,
    directory: u32,
    first_directory: u32,
    fat: u32,
    first_mini: u32,
    mini: u32,
    first_difat: u32,
    difat: u32,
}

impl Header {
    fn parse(b: &[u8; 512], length: u64) -> Result<Self, ArchiveError> {
        if !b.starts_with(SIGNATURE)
            || b[8..24] != [0; 16]
            || b[34..40] != [0; 6]
            || short(b, 28) != 0xfffe
            || short(b, 32) != 6
            || word(b, 56) != CUTOFF as u32
        {
            return Err(bad(
                "signature, reserved fields, byte order or mini-stream layout",
            ));
        }
        let version = short(b, 26);
        let sector = match (version, short(b, 30)) {
            (3, 9) if word(b, 40) == 0 => 512,
            (4, 12) if word(b, 40) != 0 => 4096,
            _ => {
                return Err(bad(
                    "expected version 3 with 512-byte sectors or version 4 with 4096-byte sectors",
                ));
            }
        };
        // Windows Installer can end a file at the last byte of a stream.
        // Count the partial sector here and validate its owner during mapping.
        let count = length.div_ceil(sector as u64);
        if count < 3 || count > u64::from(MAX_SECTOR) + 2 {
            return Err(bad("file length is inconsistent with its sector size"));
        }
        let count = (count - 1) as u32;
        let fat = word(b, 44);
        let difat = word(b, 72);
        let mini = word(b, 64);
        let directory = word(b, 40);
        let per_sector = sector as u32 / 4;
        if fat < count.div_ceil(per_sector)
            || difat != fat.saturating_sub(109).div_ceil(per_sector - 1)
            || u64::from(fat) + u64::from(difat) + u64::from(mini) + u64::from(directory.max(1))
                > u64::from(count)
        {
            return Err(bad("allocation table counts do not fit the file"));
        }
        Ok(Self {
            version,
            sector,
            count,
            directory,
            first_directory: word(b, 48),
            fat,
            first_mini: word(b, 60),
            mini,
            first_difat: word(b, 68),
            difat,
        })
    }

    fn offset(&self, id: u32) -> Result<u64, ArchiveError> {
        if id >= self.count {
            return Err(bad("sector number is outside the file"));
        }
        Ok((u64::from(id) + 1) * self.sector as u64)
    }
}

pub(super) struct Opening<'a> {
    pub source: Arc<HostFile>,
    pub meter: ReadMeter,
    pub limits: &'a ArchiveLimits,
    pub cancel: &'a CancellationToken,
    pub progress: &'a OpenProgressSink,
    pub started: Instant,
    pub read: u64,
    pub hash: Sha256,
}

impl Opening<'_> {
    pub fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self.started.elapsed() >= self.limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded(
                "compound file opening time".into(),
            ));
        }
        Ok(())
    }

    fn metadata(&mut self, mut offset: u64, mut dst: &mut [u8]) -> Result<(), ArchiveError> {
        let size = self
            .read
            .checked_add(dst.len() as u64)
            .ok_or_else(|| bad("metadata size overflow"))?;
        if size > self.limits.max_read_bytes || size > self.limits.max_metadata_bytes {
            return Err(ArchiveError::LimitExceeded(
                "compound file metadata bytes".into(),
            ));
        }
        while !dst.is_empty() {
            self.check()?;
            let n = self.source.read_at(offset, dst)?;
            if n == 0 {
                return Err(bad("truncated metadata"));
            }
            self.hash.update(&dst[..n]);
            self.meter.add(n as u64);
            self.read += n as u64;
            dst = &mut dst[n..];
            offset += n as u64;
        }
        self.progress
            .report(OpenProgress::bytes(OpenPhase::Reading, self.read, None));
        Ok(())
    }

    /// DIFAT entries name FAT sectors. A sector cannot serve two purposes.
    /// No count from the header is used for allocation before reading.
    fn allocation(
        &mut self,
        h: &Header,
        header: &[u8; 512],
        memory: &mut IndexMemory,
    ) -> Result<Chain, ArchiveError> {
        let mut fat = Chain(Vec::new());
        memory.reserve(&mut fat.0, h.count as usize)?;
        // These scratch vectors are released before the mini FAT and
        // stream extents are built. Charge only while they are live.
        let mut scratch = IndexMemory {
            policy: memory.policy,
            bytes: memory.bytes,
        };
        let mut ids = Vec::new();
        let mut pages = Vec::new();
        let mut used = Vec::new();
        scratch.reserve(&mut ids, h.fat as usize)?;
        scratch.reserve(&mut pages, h.difat as usize)?;
        let bytes = (h.count as usize).div_ceil(8);
        scratch.reserve(&mut used, bytes)?;
        used.resize(bytes, 0u8);
        let mut mark = |id: u32| -> Result<(), ArchiveError> {
            h.offset(id)?;
            let slot = &mut used[id as usize / 8];
            let flag = 1u8 << (id % 8);
            if *slot & flag != 0 {
                return Err(bad("repeated FAT or DIFAT sector"));
            }
            *slot |= flag;
            Ok(())
        };
        let mut references = &header[76..];
        let mut next = h.first_difat;
        let mut buf = vec![0; h.sector];
        for part in 0..=h.difat {
            for field in references.as_chunks::<4>().0 {
                let id = word(field, 0);
                if ids.len() == h.fat as usize {
                    if id != FREE {
                        return Err(bad("unexpected trailing FAT sector"));
                    }
                } else {
                    mark(id)?;
                    ids.push(id);
                }
            }
            if part == h.difat {
                break;
            }
            mark(next)?;
            pages.push(next);
            self.metadata(h.offset(next)?, &mut buf)?;
            next = word(&buf, h.sector - 4);
            references = &buf[..h.sector - 4];
        }
        if next != END || ids.len() != h.fat as usize {
            return Err(bad("inconsistent DIFAT end"));
        }
        for &id in &ids {
            self.metadata(h.offset(id)?, &mut buf)?;
            fat.extend(&buf, h.count as usize);
        }
        for id in pages {
            if fat.take(id)? != DIFAT {
                return Err(bad("DIFAT sector has the wrong marker"));
            }
        }
        for id in ids {
            if fat.take(id)? != FAT {
                return Err(bad("FAT sector has the wrong marker"));
            }
        }
        Ok(fat)
    }

    pub fn parse(mut self) -> Result<Document, ArchiveError> {
        self.check()?;
        self.hash.update(self.source.len().to_le_bytes());
        let mut header = [0; 512];
        self.metadata(0, &mut header)?;
        let h = Header::parse(&header, self.source.len())?;
        // Charge the minimum bytes needed for this layout before following
        // the first DIFAT page. The directory can grow past this in v3.
        let tables = u64::from(h.fat) + u64::from(h.difat) + u64::from(h.mini);
        let required = self.read + (tables + u64::from(h.directory.max(1))) * h.sector as u64;
        if required
            > self
                .limits
                .max_read_bytes
                .min(self.limits.max_metadata_bytes)
        {
            return Err(ArchiveError::LimitExceeded(
                "compound file metadata bytes".into(),
            ));
        }
        let mut memory = IndexMemory {
            policy: self.limits.decoder_memory,
            bytes: 0,
        };
        let mut fat = self.allocation(&h, &header, &mut memory)?;
        let mut sector = vec![0; h.sector];
        let mut mini = Chain(Vec::new());
        let mini_count =
            (u64::from(h.mini) * h.sector as u64 / 4).min(u64::from(MAX_SECTOR) + 1) as usize;
        memory.reserve(&mut mini.0, mini_count)?;
        let mut next = h.first_mini;
        for _ in 0..h.mini {
            let at = h.offset(next)?;
            next = fat.take(next)?;
            self.metadata(at, &mut sector)?;
            mini.extend(&sector, mini_count);
        }
        if next != END {
            return Err(bad("inconsistent mini FAT end"));
        }

        let mut directory = Directory::default();
        let mut next = h.first_directory;
        let mut count = 0u64;
        while next != END {
            let at = h.offset(next)?;
            next = fat.take(next)?;
            count += 1;
            if count * h.sector as u64 > self.limits.max_central_directory_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "compound file directory bytes".into(),
                ));
            }
            self.metadata(at, &mut sector)?;
            directory.read(&sector, at, h.version, self.limits)?;
        }
        if h.version == 4 && count != u64::from(h.directory) {
            return Err(bad("directory sector count differs from the header"));
        }
        // All metadata sectors were read in full. An unpadded final
        // sector must end a data chain and be claimed by exactly one
        // declared stream (take replaces its end marker with FREE).
        let partial = !self.source.len().is_multiple_of(h.sector as u64);
        if partial && fat.0.last() != Some(&END) {
            return Err(bad("partial sector does not end a stream"));
        }
        let root = directory.root()?;
        let root_class = root.class;
        let mini_stream = fat.claim(root.start, root.size, &h, None, &self, &mut memory)?;
        let members = directory.members(&self, |slot| {
            if slot.size < CUTOFF {
                mini.claim(
                    slot.start,
                    slot.size,
                    &h,
                    Some(&mini_stream),
                    &self,
                    &mut memory,
                )
            } else {
                fat.claim(slot.start, slot.size, &h, None, &self, &mut memory)
            }
        })?;
        if partial && fat.0.last() != Some(&FREE) {
            return Err(bad("unclaimed partial sector"));
        }
        self.source.check_unchanged()?;
        self.check()?;
        Ok(Document {
            source: self.source,
            version: h.version,
            root_class,
            members,
            revision: format!("{:x}", self.hash.finalize()),
            read: self.read,
        })
    }
}

/// Consuming links in place rejects a cycle, a reused sector and a data
/// sector overlapping a table without a separate visited bitset per file.
struct Chain(Vec<u32>);

impl Chain {
    fn extend(&mut self, sector: &[u8], count: usize) {
        let slots = (sector.len() / 4).min(count.saturating_sub(self.0.len()));
        debug_assert!(self.0.capacity() >= count);
        self.0.extend(
            sector
                .as_chunks::<4>()
                .0
                .iter()
                .take(slots)
                .map(|field| word(field, 0)),
        );
    }

    fn take(&mut self, id: u32) -> Result<u32, ArchiveError> {
        let link = self
            .0
            .get_mut(id as usize)
            .ok_or_else(|| bad("invalid allocation chain index"))?;
        if *link == FREE {
            return Err(bad("free, cyclic or overlapping sector"));
        }
        Ok(std::mem::replace(link, FREE))
    }

    fn claim(
        &mut self,
        mut next: u32,
        length: u64,
        h: &Header,
        base: Option<&Stream>,
        opening: &Opening<'_>,
        memory: &mut IndexMemory,
    ) -> Result<Stream, ArchiveError> {
        let unit = if base.is_some() {
            MINI
        } else {
            h.sector as u64
        };
        if length.div_ceil(unit) > self.0.len() as u64 {
            return Err(bad("declared stream is larger than its allocation table"));
        }
        let mut stream = Stream::default();
        while stream.len < length {
            opening.check()?;
            let size = unit.min(length - stream.len);
            let at = if let Some(root) = base {
                let (at, left) = root.extent(u64::from(next) * MINI)?;
                if left < size {
                    return Err(bad("mini sector exceeds root stream"));
                }
                at
            } else {
                h.offset(next)?
            };
            if at + size > opening.source.len() {
                return Err(bad("stream extends past the end of the file"));
            }
            next = self.take(next)?;
            stream.append(at, size, memory)?;
        }
        if next != END {
            return Err(bad("allocation chain disagrees with stream length"));
        }
        Ok(stream)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_four_maps_sectors_and_partial_runs_beyond_four_gib() {
        let mut bytes = [0u8; 512];
        bytes.copy_from_slice(
            &include_bytes!("../../../../../tests/fixtures/compound/empty-v4.cfb")[..512],
        );
        let last = 1u32 << 20;
        let length = (u64::from(last) + 2) * 4096;
        bytes[44..48].copy_from_slice(&1025u32.to_le_bytes());
        bytes[72..76].copy_from_slice(&1u32.to_le_bytes());
        let header = Header::parse(&bytes, length).unwrap();
        let beyond = header.offset(last).unwrap();
        assert_eq!(beyond, (1u64 << 32) + 4096);
        assert!(header.offset(last + 1).is_err());
        assert!(header.offset(u32::MAX).is_err());
        assert!(Header::parse(&bytes, u64::MAX).is_err());
        let mut stream = Stream::default();
        let mut memory = IndexMemory {
            policy: ArchiveLimits::default().decoder_memory,
            bytes: 0,
        };
        stream.append(beyond, 4096, &mut memory).unwrap();
        stream.append(8192, 31, &mut memory).unwrap();
        assert_eq!(stream.extent(4095).unwrap(), (beyond + 4095, 1));
        assert_eq!(stream.extent(4096).unwrap(), (8192, 31));
        assert!(stream.extent(4127).is_err());
        assert!(stream.extent(u64::MAX).is_err());
    }
}
