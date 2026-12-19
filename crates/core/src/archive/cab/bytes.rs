//! Where the bytes of a cabinet come from: a file the user opened, a file
//! of its set found beside it, or a stream of another container. An MSI
//! package (#90) stores its cabinets as streams of its compound file, and
//! reads them through [`CabinetBytes`] without writing them out.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::ArchiveError;
use super::super::source::{PartFile, ReadSource};

/// Random access to the bytes of one cabinet.
pub(in crate::archive) trait CabinetBytes: fmt::Debug + Send + Sync {
    fn len(&self) -> u64;

    /// Read at most `buffer.len()` bytes at `offset`; zero at the end.
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError>;

    /// Fail with `SourceChanged` once the bytes are no longer the ones
    /// that were opened.
    fn check_unchanged(&self) -> Result<(), ArchiveError>;
}

/// A file of a set, held open while it is read.
#[derive(Debug)]
pub(super) struct PartBytes(pub Arc<PartFile>);

impl CabinetBytes for PartBytes {
    fn len(&self) -> u64 {
        self.0.len()
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        self.0.read_at(offset, buffer)
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.0.check_unchanged()
    }
}

/// The file an open was given, or the part of it that holds the archive,
/// every byte read from it counted.
#[derive(Debug)]
pub(super) struct HostBytes {
    pub host: Arc<dyn ReadSource>,
    pub read: Arc<AtomicU64>,
}

impl CabinetBytes for HostBytes {
    fn len(&self) -> u64 {
        self.host.len()
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let count = self.host.read_at(offset, buffer)?;
        self.read.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.host.check_unchanged()
    }
}

/// Bytes held in memory, which never change.
#[cfg(test)]
#[derive(Debug)]
pub(in crate::archive) struct MemoryBytes(pub Vec<u8>);

#[cfg(test)]
impl CabinetBytes for MemoryBytes {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let Ok(start) = usize::try_from(offset) else {
            return Ok(0);
        };
        let Some(rest) = self.0.get(start..) else {
            return Ok(0);
        };
        let count = rest.len().min(buffer.len());
        buffer[..count].copy_from_slice(&rest[..count]);
        Ok(count)
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        Ok(())
    }
}

/// One cabinet's bytes and the name messages give it.
#[derive(Clone, Debug)]
pub(in crate::archive) struct CabinetFile {
    bytes: Arc<dyn CabinetBytes>,
    name: Arc<str>,
    length: u64,
}

impl CabinetFile {
    pub(in crate::archive) fn new(bytes: Arc<dyn CabinetBytes>, name: &str) -> Self {
        Self {
            length: bytes.len(),
            bytes,
            name: name.into(),
        }
    }

    pub(in crate::archive) fn len(&self) -> u64 {
        self.length
    }

    pub(in crate::archive) fn name(&self) -> &str {
        &self.name
    }

    pub(in crate::archive) fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.bytes.check_unchanged()
    }

    /// Fill `buffer` from `offset`, or fail when the cabinet ends first.
    pub(in crate::archive) fn read_exact_at(
        &self,
        offset: u64,
        buffer: &mut [u8],
    ) -> Result<(), ArchiveError> {
        let mut filled = 0;
        while filled < buffer.len() {
            let at = offset
                .checked_add(filled as u64)
                .ok_or_else(|| self.short(offset, buffer.len()))?;
            match self.bytes.read_at(at, &mut buffer[filled..])? {
                0 => return Err(self.short(offset, buffer.len())),
                count => filled += count,
            }
        }
        Ok(())
    }

    fn short(&self, offset: u64, length: usize) -> ArchiveError {
        ArchiveError::InvalidArchive(format!(
            "“{}” ends before the {length} bytes at {offset}",
            self.name
        ))
    }
}

/// The records of a cabinet read front to back through a buffer, up to a
/// limit: names end at a NUL, so how much a record takes shows only as it
/// is read.
pub(super) struct Ahead<'a> {
    file: &'a CabinetFile,
    /// The position of `buffer[0]` in the cabinet.
    start: u64,
    buffer: Vec<u8>,
    /// How far into `buffer` the records have been taken.
    used: usize,
    limit: u64,
}

/// What one read of records asks for.
const CHUNK: usize = 16 * 1024;

impl<'a> Ahead<'a> {
    pub(super) fn new(file: &'a CabinetFile, start: u64, limit: u64) -> Self {
        Self {
            file,
            start,
            buffer: Vec::new(),
            used: 0,
            limit,
        }
    }

    pub(super) fn position(&self) -> u64 {
        self.start + self.used as u64
    }

    /// Have at least `wanted` bytes past `used` in the buffer, or as many
    /// as there are before the limit.
    fn fill(&mut self, wanted: usize) -> Result<(), ArchiveError> {
        if self.buffer.len() - self.used >= wanted {
            return Ok(());
        }
        self.buffer.drain(..self.used);
        self.start += self.used as u64;
        self.used = 0;
        let end = self.start + self.buffer.len() as u64;
        let available = self.limit.saturating_sub(end);
        let more = (wanted - self.buffer.len()).max(CHUNK) as u64;
        let step = more.min(available) as usize;
        if step == 0 {
            return Ok(());
        }
        let at = self.buffer.len();
        self.buffer.resize(at + step, 0);
        if let Err(error) = self.file.read_exact_at(end, &mut self.buffer[at..]) {
            self.buffer.truncate(at);
            return Err(error);
        }
        Ok(())
    }

    /// The next `length` bytes.
    pub(super) fn take(&mut self, length: usize) -> Result<&[u8], ArchiveError> {
        self.fill(length)?;
        if self.buffer.len() - self.used < length {
            return Err(ArchiveError::InvalidArchive(format!(
                "the cabinet's records go past its end at {}",
                self.limit
            )));
        }
        let at = self.used;
        self.used += length;
        Ok(&self.buffer[at..at + length])
    }

    /// The next name: at most 255 bytes and a NUL.
    pub(super) fn name(&mut self, what: &str) -> Result<Vec<u8>, ArchiveError> {
        self.fill(256)?;
        let rest = &self.buffer[self.used..];
        let Some((name, taken)) = super::format::take_name(rest) else {
            let at = self.position();
            return Err(ArchiveError::InvalidArchive(if rest.len() < 256 {
                format!("{what} at {at} has no end before the cabinet's records end")
            } else {
                format!("{what} at {at} is longer than the 255 bytes MS-CAB allows")
            }));
        };
        self.used += taken;
        Ok(name)
    }
}

/// The bytes an open was given, as a cabinet. WIM reads its parts through
/// this and [`part_cabinet`] too.
pub(in crate::archive) fn host_cabinet(
    host: Arc<dyn ReadSource>,
    read: Arc<AtomicU64>,
    name: &str,
) -> CabinetFile {
    CabinetFile::new(Arc::new(HostBytes { host, read }), name)
}

/// A file of a set, as a cabinet.
pub(in crate::archive) fn part_cabinet(file: Arc<PartFile>, name: &str) -> CabinetFile {
    CabinetFile::new(Arc::new(PartBytes(file)), name)
}
