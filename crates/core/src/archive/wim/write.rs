//! Writing the parts of a WIM: resources, the tables that list them, and the
//! header. Creating an image and saving changes to one both write through it.
//!
//! A resource is written once, chunk by chunk, with room left before it for
//! the table of its chunks. One that compression does not make smaller is
//! written again as it is.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};

use sha1::{Digest as _, Sha1};
use sha2::{Digest as _, Sha256};

use super::super::cab::bytes::CabinetFile as WimFile;
use super::super::free_space::SpaceChecked;
use super::super::{ArchiveError, CancellationToken};
use super::blobs::{ENTRY_BYTES, Record, Sha1Hash};
use super::codec::{ChunkEncoder, Codec};
use super::header::{HEADER_BYTES, Header, Resource};
use super::xml;

/// The entries of a chunk table held before they are written.
const TABLE_STEP: usize = 8192;
/// How much of a copied resource is read at once.
const COPY_STEP: usize = 1 << 20;
/// The bytes one hash of the integrity table covers, as DISM writes it.
pub(super) const INTEGRITY_CHUNK: u32 = 10 * 1024 * 1024;

/// Hears the data of a resource, in order.
pub(super) type Feed<'a> = &'a mut dyn FnMut(&[u8]) -> io::Result<()>;

/// A resource copied as it is stored, to compare when the file is read back.
#[derive(Clone, Copy, Debug)]
pub(super) struct Copied {
    at: u64,
    length: u64,
    sha256: [u8; 32],
}

/// What a resource written holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Content {
    /// The name the image gives the data.
    pub sha1: Sha1Hash,
    /// Tells data apart that shares a SHA-1, which the format cannot hold.
    pub sha256: [u8; 32],
}

/// The file being written.
pub(super) struct Output {
    file: BufWriter<SpaceChecked<File>>,
    at: u64,
    codec: Codec,
    chunk: u32,
    encoder: ChunkEncoder,
    packed: Vec<u8>,
    copied: Vec<Copied>,
}

/// A resource whose data is arriving.
struct Pending {
    /// Where its table of chunks goes.
    table_at: u64,
    /// The bytes of one place in that table.
    place_bytes: u64,
    places: Vec<u8>,
    /// Where the chunks start, and how many are written.
    chunks_at: u64,
    chunks: u64,
    count: u64,
    block: Vec<u8>,
}

impl Output {
    /// Start after the header, which is written last.
    pub(super) fn new(file: File, codec: Codec, chunk: u32) -> io::Result<Self> {
        let mut file = BufWriter::with_capacity(1 << 17, SpaceChecked::new(file));
        file.write_all(&[0; HEADER_BYTES as usize])?;
        Ok(Self {
            file,
            at: HEADER_BYTES,
            codec,
            chunk,
            encoder: ChunkEncoder::default(),
            packed: Vec::new(),
            copied: Vec::new(),
        })
    }

    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)?;
        self.at += bytes.len() as u64;
        Ok(())
    }

    /// Forget what was written from `at` on.
    pub(super) fn rewind(&mut self, at: u64) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(at))?;
        self.at = at;
        Ok(())
    }

    /// Write a resource of `size` bytes that `source` gives, and return where
    /// it is and what it holds. `source` is called a second time when
    /// compression does not help, and must give the same bytes.
    pub(super) fn resource(
        &mut self,
        size: u64,
        flags: u8,
        source: &mut dyn FnMut(Feed<'_>) -> Result<(), ArchiveError>,
    ) -> Result<(Resource, Content), ArchiveError> {
        let at = self.at;
        if self.codec != Codec::Stored && size > 0 {
            let packed = self.pass(size, flags | Resource::COMPRESSED, source)?;
            if packed.0.stored < size {
                return Ok(packed);
            }
            self.rewind(at)?;
            let plain = self.pass(size, flags, source)?;
            return if plain.1 == packed.1 {
                Ok(plain)
            } else {
                Err(ArchiveError::SourceChanged)
            };
        }
        self.pass(size, flags, source)
    }

    fn pass(
        &mut self,
        size: u64,
        flags: u8,
        source: &mut dyn FnMut(Feed<'_>) -> Result<(), ArchiveError>,
    ) -> Result<(Resource, Content), ArchiveError> {
        let offset = self.at;
        let mut sha1 = Sha1::new();
        let mut sha256 = Sha256::new();
        let mut seen = 0_u64;
        let mut pending = if flags & Resource::COMPRESSED != 0 {
            Some(self.begin(size)?)
        } else {
            None
        };
        source(&mut |data| {
            sha1.update(data);
            sha256.update(data);
            seen += data.len() as u64;
            match &mut pending {
                Some(pending) => self.chunked(pending, data),
                None => self.put(data),
            }
        })?;
        if let Some(mut pending) = pending {
            self.chunk(&mut pending)?;
            self.flush_places(&mut pending)?;
        }
        if seen != size {
            return Err(ArchiveError::SourceChanged);
        }
        Ok((
            Resource {
                stored: self.at - offset,
                flags,
                offset,
                original: size,
            },
            Content {
                sha1: sha1.finalize().into(),
                sha256: sha256.finalize().into(),
            },
        ))
    }

    /// Leave room for the table of the chunks of a resource.
    fn begin(&mut self, size: u64) -> io::Result<Pending> {
        let count = size.div_ceil(self.chunk.into());
        let place_bytes = if size > u64::from(u32::MAX) { 8 } else { 4 };
        let table_at = self.at;
        // The first chunk starts at 0, so the table leaves it out.
        self.at += (count - 1) * place_bytes;
        self.file.seek(SeekFrom::Start(self.at))?;
        Ok(Pending {
            table_at,
            place_bytes,
            places: Vec::new(),
            chunks_at: self.at,
            chunks: 0,
            count,
            block: Vec::with_capacity(self.chunk as usize),
        })
    }

    fn chunked(&mut self, pending: &mut Pending, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            let take = data.len().min(self.chunk as usize - pending.block.len());
            pending.block.extend_from_slice(&data[..take]);
            data = &data[take..];
            if pending.block.len() == self.chunk as usize {
                self.chunk(pending)?;
            }
        }
        Ok(())
    }

    /// Write the chunk held, compressed when that makes it smaller.
    fn chunk(&mut self, pending: &mut Pending) -> io::Result<()> {
        if pending.block.is_empty() {
            return Ok(());
        }
        if pending.chunks == pending.count {
            return Err(io::Error::other("a file grew while it was read"));
        }
        if pending.chunks > 0 {
            let place = self.at - pending.chunks_at;
            pending
                .places
                .extend_from_slice(&place.to_le_bytes()[..pending.place_bytes as usize]);
            if pending.places.len() >= TABLE_STEP * 8 {
                self.flush_places(pending)?;
            }
        }
        pending.chunks += 1;
        let mut packed = std::mem::take(&mut self.packed);
        let smaller = self
            .encoder
            .encode(self.codec, self.chunk, &pending.block, &mut packed);
        self.put(if smaller { &packed } else { &pending.block })?;
        self.packed = packed;
        pending.block.clear();
        Ok(())
    }

    fn flush_places(&mut self, pending: &mut Pending) -> io::Result<()> {
        if pending.places.is_empty() {
            return Ok(());
        }
        self.file.seek(SeekFrom::Start(pending.table_at))?;
        self.file.write_all(&pending.places)?;
        pending.table_at += pending.places.len() as u64;
        pending.places.clear();
        self.file.seek(SeekFrom::Start(self.at))?;
        Ok(())
    }

    /// Copy a resource as `source` stores it. `read` hears the bytes copied.
    pub(super) fn copy_stored(
        &mut self,
        source: &WimFile,
        resource: Resource,
        cancel: &CancellationToken,
        read: &mut dyn FnMut(u64),
    ) -> Result<Resource, ArchiveError> {
        let offset = self.at;
        let mut hash = Sha256::new();
        let mut buffer = vec![0; COPY_STEP.min(resource.stored as usize)];
        let mut done = 0;
        while done < resource.stored {
            cancel.check()?;
            let take = (resource.stored - done).min(buffer.len() as u64) as usize;
            source.read_exact_at(resource.offset + done, &mut buffer[..take])?;
            hash.update(&buffer[..take]);
            self.put(&buffer[..take])?;
            done += take as u64;
            read(take as u64);
        }
        if resource.stored > 0 {
            self.copied.push(Copied {
                at: offset,
                length: resource.stored,
                sha256: hash.finalize().into(),
            });
        }
        Ok(Resource { offset, ..resource })
    }

    /// Write the table of `records`, the XML that `document` makes for the
    /// file's size, the integrity table and last the header. `stage` opens
    /// the file to read back what has been written; every copied resource
    /// must read as its source did.
    pub(super) fn finish(
        mut self,
        mut header: Header,
        records: &[Record],
        document: impl FnOnce(u64) -> Result<String, ArchiveError>,
        integrity: bool,
        stage: &mut dyn FnMut() -> Result<File, ArchiveError>,
        check: &mut dyn FnMut(u64) -> Result<(), ArchiveError>,
    ) -> Result<(File, Header), ArchiveError> {
        let table_at = self.at;
        for record in records {
            self.put(&record.bytes())?;
        }
        header.blobs = plain(table_at, (records.len() * ENTRY_BYTES) as u64);
        let end = self.at;
        let text = xml::encode(&document(end)?);
        self.put(&text)?;
        header.xml = plain(end, text.len() as u64);
        self.file.flush()?;
        let hashes = read_back(stage()?, end, &self.copied, integrity, check)?;
        header.integrity = Resource::default();
        if integrity {
            let at = self.at;
            let size = 12 + 20 * hashes.len();
            self.put(&(size as u32).to_le_bytes())?;
            self.put(&(hashes.len() as u32).to_le_bytes())?;
            self.put(&INTEGRITY_CHUNK.to_le_bytes())?;
            for hash in &hashes {
                self.put(hash)?;
            }
            header.integrity = plain(at, size as u64);
        }
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header.bytes())?;
        let file = self
            .file
            .into_inner()
            .map_err(io::IntoInnerError::into_error)?
            .finish()?;
        // A resource written twice can leave bytes after the end.
        file.set_len(self.at)?;
        Ok((file, header))
    }
}

/// A table stored as it is. Every writer marks these as metadata.
fn plain(offset: u64, size: u64) -> Resource {
    Resource {
        stored: size,
        flags: Resource::METADATA,
        offset,
        original: size,
    }
}

/// Read `file` from the header to `end`, compare each copied resource with
/// its source and, for `integrity`, hash every [`INTEGRITY_CHUNK`] bytes.
/// Without it only the copied resources are read.
fn read_back(
    file: File,
    end: u64,
    copied: &[Copied],
    integrity: bool,
    check: &mut dyn FnMut(u64) -> Result<(), ArchiveError>,
) -> Result<Vec<Sha1Hash>, ArchiveError> {
    let mut file = BufReader::with_capacity(COPY_STEP, file);
    file.seek(SeekFrom::Start(HEADER_BYTES))?;
    let mut hashes = Vec::new();
    let mut buffer = vec![0; COPY_STEP];
    let mut chunk = Sha1::new();
    let mut in_chunk = 0_u32;
    let mut at = HEADER_BYTES;
    let mut next = copied.iter().peekable();
    let mut resource = Sha256::new();
    while at < end {
        if !integrity {
            // Skip what nothing compares.
            match next.peek() {
                Some(copy) if copy.at > at => {
                    file.seek_relative((copy.at - at) as i64)?;
                    at = copy.at;
                }
                Some(_) => {}
                None => break,
            }
        }
        let mut most = (end - at).min(buffer.len() as u64);
        if integrity {
            most = most.min(u64::from(INTEGRITY_CHUNK - in_chunk));
        }
        // One step reads from one resource at most.
        let inside = next.peek().is_some_and(|copy| copy.at <= at);
        if let Some(copy) = next.peek() {
            let edge = if inside {
                copy.at + copy.length
            } else {
                copy.at
            };
            most = most.min(edge - at);
        }
        let bytes = &mut buffer[..most as usize];
        file.read_exact(bytes)?;
        check(most)?;
        at += most;
        if integrity {
            chunk.update(&*bytes);
            in_chunk += most as u32;
            if in_chunk == INTEGRITY_CHUNK || at == end {
                hashes.push(chunk.finalize_reset().into());
                in_chunk = 0;
            }
        }
        if inside {
            resource.update(&*bytes);
            if let Some(copy) = next.next_if(|copy| copy.at + copy.length == at) {
                let found: [u8; 32] = resource.finalize_reset().into();
                if found != copy.sha256 {
                    return Err(mismatch("the stored bytes of a copied resource"));
                }
            }
        }
    }
    Ok(hashes)
}

pub(super) fn mismatch(what: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("the staged WIM failed verification ({what})"))
}

/// A new identifier for a file whose contents are new.
pub(super) fn new_guid() -> Result<[u8; 16], ArchiveError> {
    let mut guid = [0; 16];
    getrandom::fill(&mut guid).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(guid)
}
