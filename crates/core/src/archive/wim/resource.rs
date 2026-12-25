//! The bytes of a resource, decoded one chunk at a time: a resource of any
//! size takes the memory of one chunk.
//!
//! A compressed resource starts with a table of where its chunks start, for
//! every chunk but the first. A solid resource starts with a header of its own
//! and a table of chunk sizes. A chunk that compression did not make smaller is
//! stored as it is, which its size says.

use super::super::ArchiveError;
use super::super::cab::bytes::CabinetFile as WimFile;
use super::codec::{ChunkDecoder, Codec, decoder_memory};
use super::header::{Resource, u32_at, u64_at};

/// What one read of stored bytes asks for, between checks for a limit or a
/// cancellation.
const READ_STEP: usize = 256 * 1024;
/// The entries of a chunk table read at a time.
const TABLE_STEP: u64 = 8 * 1024;
const SOLID_HEADER_BYTES: u64 = 16;

pub(super) type Sink<'s> = &'s mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>;

/// Called with the bytes read so far before each read and during a long
/// decode; an error ends the work.
pub(super) type Control<'c> = Box<dyn Fn(u64) -> Result<(), ArchiveError> + 'c>;

/// A solid resource: data of many files compressed together.
#[derive(Clone, Debug)]
pub(super) struct Solid {
    pub part: usize,
    pub codec: Codec,
    pub chunk: u32,
    /// Where its data starts in the part's run of solid data.
    pub start: u64,
    /// The bytes it decodes to.
    pub size: u64,
    /// The resource's offset, for messages.
    at: u64,
    /// Where each chunk starts in the part, and where the last one ends.
    chunks: Box<[u64]>,
}

impl Solid {
    pub(super) fn end(&self) -> u64 {
        self.start + self.size
    }

    /// The decoded size of chunk `index`.
    fn chunk_size(&self, index: u64) -> usize {
        let chunk = u64::from(self.chunk);
        (self.size - index * chunk).min(chunk) as usize
    }

    pub(super) fn decoder_memory(&self) -> u64 {
        decoder_memory(self.codec, self.size.min(self.chunk.into()))
    }

    /// The stored bytes of the chunks that hold `from..to` of this resource.
    pub(super) fn stored_range(&self, from: u64, to: u64) -> u64 {
        let chunk = u64::from(self.chunk);
        let first = (from / chunk) as usize;
        let last = to.div_ceil(chunk) as usize;
        self.chunks
            .get(last)
            .zip(self.chunks.get(first))
            .map_or(0, |(end, start)| end - start)
    }

    /// The records the index keeps, for the metadata budget.
    pub(super) fn index_bytes(&self) -> u64 {
        8 * self.chunks.len() as u64
    }
}

fn fault(file: &WimFile, at: u64, what: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("the resource at {at} of “{}” {what}", file.name()))
}

/// The entries of a resource's chunk table, read a window at a time.
struct ChunkTable {
    at: u64,
    width: u64,
    entries: u64,
    first: u64,
    window: Vec<u8>,
}

impl ChunkTable {
    fn new(resource: Resource, count: u64) -> Self {
        Self {
            at: resource.offset,
            width: if resource.original > u64::from(u32::MAX) {
                8
            } else {
                4
            },
            entries: count.saturating_sub(1),
            first: 0,
            window: Vec::new(),
        }
    }

    fn bytes(&self) -> Option<u64> {
        self.entries.checked_mul(self.width)
    }

    /// Where chunk `index` starts after the table.
    fn start(
        &mut self,
        index: u64,
        decoding: &mut Decoding<'_>,
        file: &WimFile,
    ) -> Result<u64, ArchiveError> {
        let Some(entry) = index.checked_sub(1) else {
            return Ok(0);
        };
        let held = self.window.len() as u64 / self.width;
        if entry < self.first || entry >= self.first + held {
            self.first = entry;
            let count = (self.entries - entry).min(TABLE_STEP);
            self.window.resize((count * self.width) as usize, 0);
            decoding.read(file, self.at + entry * self.width, &mut self.window)?;
        }
        let at = ((entry - self.first) * self.width) as usize;
        Ok(match self.width {
            4 => u32_at(&self.window, at).into(),
            _ => u64_at(&self.window, at),
        })
    }
}

/// Reads and decodes resources, one at a time, keeping its buffers and the
/// last chunk of a solid resource.
pub(super) struct Decoding<'c> {
    control: Control<'c>,
    read: u64,
    decoder: ChunkDecoder,
    input: Vec<u8>,
    output: Vec<u8>,
    /// The solid resource and chunk that `output` holds.
    held: Option<(usize, u64)>,
    /// The solid chunk that did not decode last, and why. Many files can be
    /// in it.
    damaged: Option<(usize, u64, ArchiveError)>,
}

impl<'c> Decoding<'c> {
    pub(super) fn new(control: Control<'c>) -> Self {
        Self {
            control,
            read: 0,
            decoder: ChunkDecoder::default(),
            input: Vec::new(),
            output: Vec::new(),
            held: None,
            damaged: None,
        }
    }

    /// The stored bytes read.
    pub(super) fn bytes_read(&self) -> u64 {
        self.read
    }

    fn read(&mut self, file: &WimFile, at: u64, buffer: &mut [u8]) -> Result<(), ArchiveError> {
        for (index, step) in buffer.chunks_mut(READ_STEP).enumerate() {
            (self.control)(self.read)?;
            file.read_exact_at(at + (index * READ_STEP) as u64, step)?;
            self.read += step.len() as u64;
        }
        Ok(())
    }

    /// Decode `input` into the `size` bytes of `output`.
    fn decode(&mut self, codec: Codec, chunk: u32, size: usize) -> Result<(), DecodeError> {
        self.output.resize(size, 0);
        if self.input.len() == size {
            self.output.copy_from_slice(&self.input);
            return Ok(());
        }
        if self.input.len() > size {
            return Err(DecodeError::Data(format!(
                "is stored in {} bytes and decodes to {size}",
                self.input.len()
            )));
        }
        let mut stopped = None;
        let result =
            self.decoder.decode(
                codec,
                chunk,
                &self.input,
                &mut self.output,
                &mut || match (self.control)(self.read) {
                    Ok(()) => true,
                    Err(error) => {
                        stopped = Some(error);
                        false
                    }
                },
            );
        match (stopped, result) {
            (Some(error), _) => Err(DecodeError::Stopped(error)),
            (None, result) => result.map_err(|error| {
                DecodeError::Data(format!("does not decode as {}: {error}", codec.label()))
            }),
        }
    }

    /// Copy the data of `resource`, which is not solid, to `sink`.
    pub(super) fn copy_resource(
        &mut self,
        file: &WimFile,
        (codec, chunk): (Codec, u32),
        resource: Resource,
        sink: Sink<'_>,
    ) -> Result<(), ArchiveError> {
        self.held = None;
        let bad = |what: String| fault(file, resource.offset, what);
        let end = resource
            .end()
            .filter(|end| *end <= file.len())
            .ok_or_else(|| {
                bad(format!(
                    "has {} bytes, and the file ends at {}",
                    resource.stored,
                    file.len()
                ))
            })?;
        if resource.is_solid() || resource.is_spanned() {
            return Err(ArchiveError::Unsupported(format!(
                "a resource of “{}” is stored in a way ArcForge does not read (flags {:#x})",
                file.name(),
                resource.flags
            )));
        }
        if !resource.is_compressed() {
            if resource.stored != resource.original {
                return Err(bad(format!(
                    "is not compressed and has the sizes {} and {}",
                    resource.stored, resource.original
                )));
            }
            let mut at = resource.offset;
            let mut buffer = std::mem::take(&mut self.input);
            while at < end {
                buffer.resize((end - at).min(READ_STEP as u64) as usize, 0);
                self.read(file, at, &mut buffer)?;
                sink(&buffer)?;
                at += buffer.len() as u64;
            }
            self.input = buffer;
            return Ok(());
        }
        let count = resource.original.div_ceil(chunk.into());
        let mut table = ChunkTable::new(resource, count);
        let data = table
            .bytes()
            .and_then(|table| resource.stored.checked_sub(table))
            .ok_or_else(|| {
                bad(format!(
                    "decodes to {} bytes, and its {count} chunks do not fit in {} bytes",
                    resource.original, resource.stored
                ))
            })?;
        let base = end - data;
        for index in 0..count {
            let from = table.start(index, self, file)?;
            let to = if index + 1 == count {
                data
            } else {
                table.start(index + 1, self, file)?
            };
            let size = (resource.original - index * u64::from(chunk)).min(chunk.into()) as usize;
            let stored = to
                .checked_sub(from)
                .filter(|stored| to <= data && *stored <= size as u64)
                .ok_or_else(|| bad(format!("has chunk {index} at {from}..{to}")))?;
            let mut input = std::mem::take(&mut self.input);
            input.resize(stored as usize, 0);
            let read = self.read(file, base + from, &mut input);
            self.input = input;
            read?;
            self.decode(codec, chunk, size).map_err(|error| {
                error.of(|what| bad(format!("is damaged: chunk {index} {what}")))
            })?;
            sink(&self.output)?;
        }
        Ok(())
    }

    /// The data of `resource` in memory, at most `most` bytes of it.
    pub(super) fn whole(
        &mut self,
        file: &WimFile,
        coding: (Codec, u32),
        resource: Resource,
        most: u64,
    ) -> Result<Vec<u8>, ArchiveError> {
        if resource.original > most {
            return Err(fault(
                file,
                resource.offset,
                format!(
                    "decodes to {} bytes, more than the {most} bytes such a resource may have",
                    resource.original
                ),
            ));
        }
        let mut bytes = Vec::new();
        self.copy_resource(file, coding, resource, &mut |chunk| {
            bytes.extend_from_slice(chunk);
            Ok(())
        })?;
        Ok(bytes)
    }

    /// Read the header and chunk table of the solid resource `resource`,
    /// whose data starts at `start` of its part's run. `room` is how many
    /// chunks the metadata budget has room for.
    pub(super) fn solid(
        &mut self,
        file: &WimFile,
        part: usize,
        resource: Resource,
        start: u64,
        room: u64,
    ) -> Result<Solid, ArchiveError> {
        let at = resource.offset;
        let bad = |what: String| fault(file, at, what);
        resource
            .end()
            .filter(|end| *end <= file.len())
            .ok_or_else(|| {
                bad(format!(
                    "has {} bytes, and the file ends at {}",
                    resource.stored,
                    file.len()
                ))
            })?;
        let mut header = [0; SOLID_HEADER_BYTES as usize];
        if resource.stored < SOLID_HEADER_BYTES {
            return Err(bad("is shorter than a solid resource's header".into()));
        }
        self.read(file, at, &mut header)?;
        let size = u64_at(&header, 0);
        let number = u32_at(&header, 12);
        let codec = Codec::from_number(number).ok_or_else(|| {
            ArchiveError::Unsupported(format!(
                "a solid resource of “{}” uses compression {number}, which ArcForge does not know",
                file.name()
            ))
        })?;
        let chunk = match codec {
            Codec::Stored => {
                return Err(ArchiveError::Unsupported(format!(
                    "a solid resource of “{}” is not compressed",
                    file.name()
                )));
            }
            codec => codec.chunk_size(u32_at(&header, 8))?,
        };
        let count = size.div_ceil(chunk.into());
        let data = count
            .checked_mul(4)
            .and_then(|table| table.checked_add(SOLID_HEADER_BYTES))
            .filter(|table| *table <= resource.stored)
            .ok_or_else(|| {
                bad(format!(
                    "decodes to {size} bytes, and its {count} chunks do not fit in {} bytes",
                    resource.stored
                ))
            })?;
        start
            .checked_add(size)
            .ok_or_else(|| bad("makes the solid data longer than a file can be".into()))?;
        if count > room {
            return Err(ArchiveError::LimitExceeded("WIM metadata bytes".into()));
        }
        let mut sizes = vec![0; (4 * count) as usize];
        self.read(file, at + SOLID_HEADER_BYTES, &mut sizes)?;
        let end = at + resource.stored;
        let mut chunks = Vec::with_capacity(count as usize + 1);
        let mut position = at + data;
        chunks.push(position);
        for (index, entry) in sizes.as_chunks::<4>().0.iter().enumerate() {
            let stored = u32::from_le_bytes(*entry);
            position += u64::from(stored);
            if position > end || stored > chunk {
                return Err(bad(format!(
                    "gives chunk {index} {stored} bytes, which do not fit in it"
                )));
            }
            chunks.push(position);
        }
        Ok(Solid {
            part,
            codec,
            chunk,
            start,
            size,
            at,
            chunks: chunks.into(),
        })
    }

    /// Whether the last chunk read is chunk `index` of solid resource `id`.
    pub(super) fn holds(&self, id: usize, index: u64) -> bool {
        self.held == Some((id, index))
    }

    /// Chunk `index` of the solid resource `id`, decoded.
    pub(super) fn solid_chunk(
        &mut self,
        file: &WimFile,
        id: usize,
        solid: &Solid,
        index: u64,
    ) -> Result<&[u8], ArchiveError> {
        if !self.holds(id, index) {
            if let Some((resource, chunk, error)) = &self.damaged
                && (*resource, *chunk) == (id, index)
            {
                return Err(error.clone());
            }
            self.held = None;
            let bad =
                |what: String| fault(file, solid.at, format!("is damaged: chunk {index} {what}"));
            let (from, to) = (
                solid.chunks[index as usize],
                solid.chunks[index as usize + 1],
            );
            let mut input = std::mem::take(&mut self.input);
            input.resize((to - from) as usize, 0);
            let read = self.read(file, from, &mut input);
            self.input = input;
            read?;
            let decoded = self
                .decode(solid.codec, solid.chunk, solid.chunk_size(index))
                .map_err(|error| error.of(bad));
            if let Err(error @ ArchiveError::InvalidArchive(_)) = &decoded {
                self.damaged = Some((id, index, error.clone()));
            }
            decoded?;
            self.held = Some((id, index));
        }
        Ok(&self.output)
    }
}

/// Why a chunk was not decoded.
enum DecodeError {
    Data(String),
    /// The control ended the work.
    Stopped(ArchiveError),
}

impl DecodeError {
    fn of(self, data: impl FnOnce(String) -> ArchiveError) -> ArchiveError {
        match self {
            Self::Data(what) => data(what),
            Self::Stopped(error) => error,
        }
    }
}
