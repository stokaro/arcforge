//! Writes new entries of a ZIP one after another, and then the directory.
//!
//! [`create`](super) writes its archives with this, as one file and in
//! parts, and so does the [writer to an open file](super::entries). Where
//! the sizes of an entry go is the only thing they choose.

use std::cell::Cell;
use std::io::{self, Write};
use std::rc::Rc;

use crc32fast::Hasher;

use super::super::crypt::{AES_METHOD, AES_VERSION, AesEncoder, AesField, ENCRYPTED_FLAG};
use super::super::headers::{checked_write_end, classic_u32};
use super::super::representation::UTF8_FLAG;
use super::super::rewrite::{CentralFields, archive_footer, write_central};
use super::compress::{Compressor, Deflated, method_id};
use crate::archive::zip_metadata::EntryTime;
use crate::archive::zip_metadata::policy::PADDING_FIELD;
use crate::archive::{
    ArchiveError, ArchivePassword, CreateCompression, MAX_CLASSIC_FILE_BYTES, ZipSizeMode,
};

/// The flag of an entry whose LZMA data has an end marker.
const END_MARKER: u16 = 1 << 1;
/// The flag of an entry with a data descriptor.
const DESCRIBED: u16 = 1 << 3;
/// The version of the format that ZIP64 needs.
const ZIP64_VERSION: u16 = 45;
/// The field with the two sizes of an entry that needs it, or a
/// [`PADDING_FIELD`] in its place.
const ZIP64_FIELD: u16 = 1;
const SIZES_LENGTH: usize = 16;

/// Where the records go.
pub(super) trait Sink: Write {
    /// Whether [`patch`](Self::patch) and [`cut`](Self::cut) work.
    fn seeks(&self) -> bool {
        false
    }

    /// Replace the bytes from `at` on, all of which were written.
    fn patch(&mut self, _at: u64, _bytes: &[u8]) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::NotSeekable))
    }

    /// Drop every byte from `end` on, also after a write that failed.
    fn cut(&mut self, _end: u64) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::NotSeekable))
    }

    /// The last byte of an entry was written.
    fn end_entry(&mut self) -> io::Result<()> {
        Ok(())
    }

    /// Records that start at `start` with `head` are complete, and their last
    /// byte is the last one that was written. A sink that can look again
    /// checks both ends of them when it is flushed.
    fn remember(&mut self, _start: u64, _head: &[u8]) {}
}

/// A writer that takes the records in order and nothing else.
pub(super) struct InOrder<W>(pub W);

impl<W: Write> Write for InOrder<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl<W: Write> Sink for InOrder<W> {}

/// Where the sizes and the checksum of an entry go.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Sizes {
    /// In a data descriptor after the data.
    Described,
    /// In the local header, where many programs that read a ZIP in order
    /// need them. An entry whose compressed data ends within this many
    /// bytes is held until then. A longer one gets a descriptor in a sink
    /// that cannot patch.
    InHeader { held: usize },
}

/// What the headers of an entry say besides its data.
#[derive(Clone, Copy)]
pub(super) struct Record<'a> {
    /// With a `/` at its end for a folder.
    pub name: &'a str,
    /// The bytes to store instead, when they are not UTF-8. Nothing says
    /// their encoding.
    pub raw_name: Option<&'a [u8]>,
    pub folder: bool,
    pub compression: CreateCompression,
    pub time: EntryTime,
    pub attributes: u32,
    pub comment: &'a str,
    pub password: Option<&'a ArchivePassword>,
    /// The bytes the entry has, where that is known.
    pub size: Option<u64>,
}

/// The data of an entry as it was written.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Written {
    pub size: u64,
    pub compressed: u64,
    /// Of the plain data.
    pub crc32: u32,
}

impl Written {
    fn needs_zip64(self) -> bool {
        classic_u32(self.size.max(self.compressed)) == u32::MAX
    }
}

/// The whole archive as it was written.
#[derive(Clone, Copy, Debug)]
pub(super) struct WrittenZip {
    pub length: u64,
    pub entries: u64,
}

pub(super) struct EntryWriter<S: Sink> {
    sink: S,
    sizes: Sizes,
    allow_zip64: bool,
    /// The bytes of the archive so far.
    at: u64,
    /// The central directory so far.
    directory: Vec<u8>,
    entries: u64,
    /// Where an entry starts that is not complete.
    unfinished: Option<u64>,
}

impl<S: Sink> EntryWriter<S> {
    pub(super) fn new(sink: S, sizes: Sizes, mode: ZipSizeMode) -> Self {
        Self {
            sink,
            sizes,
            allow_zip64: mode == ZipSizeMode::AllowZip64,
            at: 0,
            directory: Vec::new(),
            entries: 0,
            unfinished: None,
        }
    }

    pub(super) fn entries(&self) -> u64 {
        self.entries
    }

    #[cfg(test)]
    pub(super) fn at(&self) -> u64 {
        self.at
    }

    /// Whether an entry was given up after its first byte was written.
    pub(super) fn is_broken(&self) -> bool {
        self.unfinished.is_some()
    }

    /// Cut an entry off that did not end, so that another can follow.
    pub(super) fn recover(&mut self) -> io::Result<()> {
        if let Some(start) = self.unfinished {
            self.sink.cut(start)?;
            self.at = start;
            self.unfinished = None;
        }
        Ok(())
    }

    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.sink.write_all(bytes)?;
        self.at = checked_write_end(self.at, bytes.len() as u64).map_err(io::Error::other)?;
        Ok(())
    }

    /// Start a file or a link. Its data goes into the returned writer.
    /// Dropped without [`EntryData::finish`], it leaves the entry undone.
    pub(super) fn start<'w>(
        &'w mut self,
        record: &Record<'_>,
    ) -> Result<EntryData<'w, S>, ArchiveError> {
        let open = Rc::new(Cell::new(true));
        let output = self.output(record, Rc::clone(&open))?;
        let output = match record.password {
            Some(password) => Sealed::Encrypted(Box::new(AesEncoder::new(output, password)?)),
            None => Sealed::Plain(output),
        };
        Ok(EntryData {
            encoder: Some(Compressor::new(record.compression, record.size, output)?),
            open,
            checksum: Hasher::new(),
            size: 0,
        })
    }

    /// Write a file whose data was compressed whole.
    pub(super) fn write_deflated(
        &mut self,
        record: &Record<'_>,
        data: &Deflated,
    ) -> Result<Written, ArchiveError> {
        let mut output = self.output(record, Rc::new(Cell::new(true)))?;
        output.write_all(&data.output)?;
        output.end(data.size, data.crc32)
    }

    pub(super) fn write_folder(&mut self, record: &Record<'_>) -> Result<(), ArchiveError> {
        self.output(record, Rc::new(Cell::new(true)))?
            .end(0, 0)
            .map(|_| ())
    }

    fn output<'w>(
        &'w mut self,
        record: &Record<'_>,
        open: Rc<Cell<bool>>,
    ) -> Result<EntryOutput<'w, S>, ArchiveError> {
        self.recover()?;
        let head = Head::new(record, self.allow_zip64)?;
        Ok(EntryOutput {
            start: self.at,
            writer: self,
            head,
            held: Vec::new(),
            started: false,
            compressed: 0,
            open,
        })
    }

    /// Write the directory for a sink that writes the end records itself.
    pub(super) fn finish_directory(mut self) -> Result<S, ArchiveError> {
        self.recover()?;
        let directory = std::mem::take(&mut self.directory);
        self.put(&directory)?;
        Ok(self.sink)
    }

    /// Write the directory and the end records.
    pub(super) fn finish(mut self, comment: &[u8]) -> Result<(S, WrittenZip), ArchiveError> {
        self.recover()?;
        let directory = std::mem::take(&mut self.directory);
        // A reader looks for a ZIP64 locator right before the end record.
        let lookalike = self.allow_zip64
            && directory
                .len()
                .checked_sub(20)
                .is_some_and(|at| directory[at..].starts_with(b"PK\x06\x07"));
        let footer = archive_footer(
            self.at,
            directory.len() as u64,
            self.entries,
            comment,
            lookalike,
        )?;
        if !self.allow_zip64 && footer.len() > 22 + comment.len() {
            return Err(needs_zip64());
        }
        let start = self.at;
        self.put(&directory)?;
        self.put(&footer)?;
        let head = if directory.is_empty() {
            &footer
        } else {
            &directory[..46]
        };
        self.sink.remember(start, head);
        self.sink.flush()?;
        let written = WrittenZip {
            length: self.at,
            entries: self.entries,
        };
        Ok((self.sink, written))
    }
}

pub(super) fn needs_zip64() -> ArchiveError {
    ArchiveError::LimitExceeded("archive would require ZIP64".into())
}

/// The most that the headers of an entry need beside its name and comment:
/// the fields that all have, a time and an encryption, and 24 bytes and a
/// field for ZIP64.
const AROUND_NAME: usize = 46 + 9 + 11 + 4 + 24;

/// Whether the headers of an entry can hold this name and comment.
pub(super) fn fits(name: &str, comment: &str) -> bool {
    AROUND_NAME + name.len() + comment.len() <= usize::from(u16::MAX)
}

/// The headers of one entry, without what its data gives them.
struct Head {
    name: Box<[u8]>,
    comment: Box<[u8]>,
    folder: bool,
    /// The method field, and the method under the encryption.
    method: u16,
    flags: u16,
    version: u16,
    time: EntryTime,
    attributes: u32,
    /// The extra fields but the one for ZIP64.
    extra: Vec<u8>,
    encrypted: bool,
    /// The sizes are known to need ZIP64.
    wide: bool,
    allow_zip64: bool,
}

/// What a local header says of the data.
#[derive(Clone, Copy)]
enum LocalSizes {
    /// They follow the data.
    Described,
    /// These, with a field for ZIP64 kept free when they do not need it.
    Known { data: Written, room: bool },
}

impl Head {
    fn new(record: &Record<'_>, allow_zip64: bool) -> Result<Self, ArchiveError> {
        let encrypted = record.password.is_some() && !record.folder;
        let compression = if record.folder {
            CreateCompression::Stored
        } else {
            record.compression
        };
        let method = method_id(compression);
        let mut extra = record.time.extra();
        let mut flags = 0;
        let mut version = match method {
            0 if !record.folder => 10,
            0 | 8 => 20,
            12 => 46,
            _ => 63,
        };
        let mut added = 0;
        if encrypted {
            let field = AesField::written(method);
            extra.extend_from_slice(&field.extra());
            added = field.overhead();
            flags |= ENCRYPTED_FLAG;
            version = version.max(AES_VERSION);
        }
        if matches!(compression, CreateCompression::Lzma { .. }) {
            flags |= END_MARKER;
        }
        let name = record.raw_name.unwrap_or(record.name.as_bytes());
        if record.raw_name.is_none() && (!record.name.is_ascii() || !record.comment.is_ascii()) {
            flags |= UTF8_FLAG;
        }
        if !fits(record.name, record.comment) {
            return Err(ArchiveError::Unsupported(
                "the name and the comment of a ZIP entry have at most 64 KiB together".into(),
            ));
        }
        let wide = allow_zip64
            && record
                .size
                .is_some_and(|size| size.saturating_add(added) > MAX_CLASSIC_FILE_BYTES);
        Ok(Self {
            name: name.into(),
            comment: record.comment.as_bytes().into(),
            folder: record.folder,
            method: if encrypted { AES_METHOD } else { method },
            flags,
            version: version.max(if wide { ZIP64_VERSION } else { 0 }),
            time: record.time,
            attributes: record.attributes,
            extra,
            encrypted,
            wide,
            allow_zip64,
        })
    }

    /// AE-2 records no checksum of the plain data.
    fn checksum(&self, data: Written) -> u32 {
        if self.encrypted { 0 } else { data.crc32 }
    }

    fn local(&self, sizes: LocalSizes) -> Result<Vec<u8>, ArchiveError> {
        let mut header = [0_u8; 30];
        header[..4].copy_from_slice(b"PK\x03\x04");
        let mut flags = self.flags;
        let mut version = self.version;
        let mut field = None;
        match sizes {
            LocalSizes::Described => {
                flags |= DESCRIBED;
                if self.wide {
                    field = Some((ZIP64_FIELD, [0; SIZES_LENGTH]));
                }
            }
            LocalSizes::Known { data, room } => {
                header[14..18].copy_from_slice(&self.checksum(data).to_le_bytes());
                if data.needs_zip64() {
                    let mut wide = [0; SIZES_LENGTH];
                    wide[..8].copy_from_slice(&data.size.to_le_bytes());
                    wide[8..].copy_from_slice(&data.compressed.to_le_bytes());
                    field = Some((ZIP64_FIELD, wide));
                    header[18..26].fill(0xff);
                    version = version.max(ZIP64_VERSION);
                } else {
                    if room {
                        field = Some((PADDING_FIELD, [0; SIZES_LENGTH]));
                    }
                    header[18..22].copy_from_slice(&classic_u32(data.compressed).to_le_bytes());
                    header[22..26].copy_from_slice(&classic_u32(data.size).to_le_bytes());
                }
            }
        }
        header[4..6].copy_from_slice(&version.to_le_bytes());
        header[6..8].copy_from_slice(&flags.to_le_bytes());
        header[8..10].copy_from_slice(&self.method.to_le_bytes());
        header[10..12].copy_from_slice(&self.time.dos_time.to_le_bytes());
        header[12..14].copy_from_slice(&self.time.dos_date.to_le_bytes());
        let extra = self.extra.len() + field.map_or(0, |_| 4 + SIZES_LENGTH);
        header[26..28].copy_from_slice(&(self.name.len() as u16).to_le_bytes());
        header[28..30].copy_from_slice(&(extra as u16).to_le_bytes());
        let mut record = Vec::with_capacity(header.len() + self.name.len() + extra);
        record.extend_from_slice(&header);
        record.extend_from_slice(&self.name);
        if let Some((id, payload)) = field {
            record.extend_from_slice(&id.to_le_bytes());
            record.extend_from_slice(&(SIZES_LENGTH as u16).to_le_bytes());
            record.extend_from_slice(&payload);
        }
        record.extend_from_slice(&self.extra);
        Ok(record)
    }

    fn descriptor(&self, data: Written) -> Vec<u8> {
        let mut record = Vec::with_capacity(24);
        record.extend_from_slice(b"PK\x07\x08");
        record.extend_from_slice(&self.checksum(data).to_le_bytes());
        if self.wide || data.needs_zip64() {
            record.extend_from_slice(&data.compressed.to_le_bytes());
            record.extend_from_slice(&data.size.to_le_bytes());
        } else {
            record.extend_from_slice(&classic_u32(data.compressed).to_le_bytes());
            record.extend_from_slice(&classic_u32(data.size).to_le_bytes());
        }
        record
    }

    fn write_central(
        &self,
        directory: &mut Vec<u8>,
        data: Written,
        offset: u64,
        described: bool,
    ) -> Result<(), ArchiveError> {
        let mut header = [0_u8; 46];
        header[..4].copy_from_slice(b"PK\x01\x02");
        // Made by Unix, so readers apply the mode bits.
        let version = if data.needs_zip64() && !described {
            self.version.max(ZIP64_VERSION)
        } else {
            self.version
        };
        header[4..6].copy_from_slice(&(0x0300 | version).to_le_bytes());
        header[6..8].copy_from_slice(&version.to_le_bytes());
        header[10..12].copy_from_slice(&self.method.to_le_bytes());
        header[12..14].copy_from_slice(&self.time.dos_time.to_le_bytes());
        header[14..16].copy_from_slice(&self.time.dos_date.to_le_bytes());
        header[16..20].copy_from_slice(&self.checksum(data).to_le_bytes());
        header[38..42].copy_from_slice(&self.attributes.to_le_bytes());
        // An empty ZIP64 field in front is where the sizes go, if any do.
        let mut extra = Vec::with_capacity(4 + self.extra.len());
        extra.extend_from_slice(&ZIP64_FIELD.to_le_bytes());
        extra.extend_from_slice(&[0; 2]);
        extra.extend_from_slice(&self.extra);
        write_central(
            directory,
            header,
            &CentralFields {
                flags: self.flags | if described { DESCRIBED } else { 0 },
                sizes: (data.size, data.compressed),
                offset,
                needs_central_sizes: self.wide || data.needs_zip64(),
                local_version: version,
                name: &self.name,
                extra: &extra,
                comment: &self.comment,
            },
        )?;
        Ok(())
    }
}

/// Takes the bytes of one entry as the archive stores them, and puts its
/// records around them.
struct EntryOutput<'w, S: Sink> {
    writer: &'w mut EntryWriter<S>,
    head: Head,
    start: u64,
    held: Vec<u8>,
    /// The local header is written.
    started: bool,
    compressed: u64,
    /// Cleared when the entry is given up. The encoders above complete
    /// their data when they are dropped, and that has to go nowhere.
    open: Rc<Cell<bool>>,
}

impl<S: Sink> EntryOutput<'_, S> {
    fn limit(&self) -> usize {
        match self.writer.sizes {
            Sizes::Described => 0,
            Sizes::InHeader { held } => held,
        }
    }

    fn described(&self) -> bool {
        !self.head.folder
            && match self.writer.sizes {
                Sizes::Described => true,
                Sizes::InHeader { .. } => self.started && !self.writer.sink.seeks(),
            }
    }

    /// Write the header of an entry that is longer than what is held, and
    /// what was held.
    fn begin(&mut self) -> Result<(), ArchiveError> {
        self.started = true;
        self.writer.unfinished = Some(self.start);
        let sizes = if self.described() {
            LocalSizes::Described
        } else {
            LocalSizes::Known {
                data: Written::default(),
                room: true,
            }
        };
        let header = self.head.local(sizes)?;
        self.writer.put(&header)?;
        let held = std::mem::take(&mut self.held);
        self.writer.put(&held)?;
        Ok(())
    }

    /// The data is complete.
    fn end(mut self, size: u64, crc32: u32) -> Result<Written, ArchiveError> {
        let data = Written {
            size,
            compressed: self.compressed,
            crc32,
        };
        if !self.head.allow_zip64 && data.needs_zip64() {
            return Err(needs_zip64());
        }
        let mut header = Vec::new();
        if !self.started && !self.described() {
            header = self.head.local(LocalSizes::Known { data, room: false })?;
            self.writer.unfinished = Some(self.start);
            self.writer.put(&header)?;
            self.writer.put(&self.held)?;
        } else {
            if !self.started {
                self.begin()?;
            }
            if self.described() {
                let descriptor = self.head.descriptor(data);
                self.writer.put(&descriptor)?;
            } else {
                header = self.head.local(LocalSizes::Known { data, room: true })?;
                self.writer.sink.patch(self.start, &header)?;
            }
        }
        self.writer.sink.end_entry()?;
        let described = self.described();
        self.head
            .write_central(&mut self.writer.directory, data, self.start, described)?;
        self.writer.sink.remember(self.start, &header);
        self.writer.entries += 1;
        self.writer.unfinished = None;
        Ok(data)
    }
}

impl<S: Sink> Write for EntryOutput<'_, S> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !self.open.get() {
            return Err(io::Error::other("the ZIP entry was given up"));
        }
        if !self.started {
            if self.held.len() + bytes.len() <= self.limit() {
                self.held.extend_from_slice(bytes);
                self.compressed += bytes.len() as u64;
                return Ok(bytes.len());
            }
            self.begin().map_err(io::Error::other)?;
        }
        self.writer.put(bytes)?;
        self.compressed =
            checked_write_end(self.compressed, bytes.len() as u64).map_err(io::Error::other)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The data of an entry under its compression, encrypted when there is a
/// password.
enum Sealed<W: Write> {
    Plain(W),
    // Boxed: the encoder holds AES's key schedule and HMAC state.
    Encrypted(Box<AesEncoder<W>>),
}

impl<W: Write> Sealed<W> {
    fn finish(self) -> Result<W, ArchiveError> {
        Ok(match self {
            Self::Plain(output) => output,
            Self::Encrypted(encoder) => encoder.finish()?.0,
        })
    }
}

impl<W: Write> Write for Sealed<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(output) => output.write(bytes),
            Self::Encrypted(encoder) => encoder.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Takes the plain data of one entry.
pub(super) struct EntryData<'w, S: Sink> {
    encoder: Option<Compressor<Sealed<EntryOutput<'w, S>>>>,
    open: Rc<Cell<bool>>,
    checksum: Hasher,
    size: u64,
}

impl<S: Sink> EntryData<'_, S> {
    pub(super) fn finish(mut self) -> Result<Written, ArchiveError> {
        let encoder = self
            .encoder
            .take()
            .ok_or_else(|| ArchiveError::Io("the ZIP entry was already finished".into()))?;
        let output = encoder.finish()?.finish()?;
        output.end(self.size, self.checksum.clone().finalize())
    }
}

impl<S: Sink> Write for EntryData<'_, S> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.encoder
            .as_mut()
            .ok_or_else(|| io::Error::other("the ZIP entry was already finished"))?
            .write_all(bytes)?;
        self.checksum.update(bytes);
        self.size = checked_write_end(self.size, bytes.len() as u64).map_err(io::Error::other)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<S: Sink> Drop for EntryData<'_, S> {
    fn drop(&mut self) {
        self.open.set(false);
    }
}
