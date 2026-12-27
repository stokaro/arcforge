//! A ZIP written to an open file or a stream, entry by entry, from readers.
//!
//! [`create`](super) makes an archive of files on a disk and puts it in its
//! place when it was read back. This writes what a program gives it, to
//! where the program says, with the same records. An entry that fails is
//! cut off a file again, so the archive goes on without it.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::time::{Instant, SystemTime};

use super::records::{EntryWriter, Record, Sink, Sizes};
use super::{compress, external_attributes, remaining_time};
use crate::archive::capabilities::require_creating;
use crate::archive::clock::local_zone;
use crate::archive::extraction::{ExtractionLimits, validate_archive_path};
use crate::archive::free_space::SpaceChecked;
use crate::archive::zip_metadata::EntryTime;
use crate::archive::{
    ArchiveError, ArchivePassword, CancellationToken, CreateCompression, StreamLimits, ZipSizeMode,
};

/// What is read at a time, and what an encoder gets at a time.
const CHUNK: usize = 64 * 1024;
/// How much compressed data of an entry is held until its header is written.
const HELD: usize = 64 * 1024;
/// How much is gathered for one write to the file.
const GATHERED: usize = 128 * 1024;

/// An entry to add, besides its data.
#[derive(Clone, Copy, Debug)]
pub struct NewZipEntry<'a> {
    /// The path in the archive, with `/` between the folders.
    pub name: &'a str,
    /// Not used for a folder.
    pub compression: CreateCompression,
    /// Without it, the first time that a ZIP can record.
    pub modified: Option<SystemTime>,
    /// The permission bits. Without them, 644 for a file and 755 for a
    /// folder.
    pub unix_mode: Option<u32>,
    pub comment: &'a str,
}

/// What an entry has in the archive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WrittenZipEntry {
    pub size: u64,
    /// What it takes in the archive, without its headers.
    pub compressed_size: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ZipEntriesSummary {
    pub entries: u64,
    /// The bytes of the archive.
    pub length: u64,
}

/// Why an entry was not added.
#[derive(Debug)]
pub enum AddZipEntryError {
    /// The name is not one that a ZIP of ArcForge has, for this reason.
    Name(String),
    /// An entry has this name already.
    Duplicate,
    /// The reader failed.
    Reader(io::Error),
    /// Anything else, such as a write that failed, a limit or a stop.
    Archive(ArchiveError),
}

impl From<ArchiveError> for AddZipEntryError {
    fn from(error: ArchiveError) -> Self {
        Self::Archive(error)
    }
}

impl From<io::Error> for AddZipEntryError {
    fn from(error: io::Error) -> Self {
        Self::Archive(error.into())
    }
}

/// Writes a ZIP one entry at a time. The archive is complete once
/// [`finish`](Self::finish) returned without an error, and not before.
pub struct ZipEntries<'a> {
    writer: EntryWriter<Box<dyn Sink + Send + 'a>>,
    names: HashSet<Box<str>>,
    password: Option<ArchivePassword>,
    limits: StreamLimits,
    cancel: CancellationToken,
    started: Instant,
    /// The bytes read for the entries, those that were given up included.
    read: u64,
    chunk: Vec<u8>,
}

impl<'a> ZipEntries<'a> {
    /// Write to `file`, which has to be empty and open for writing.
    pub fn in_file(
        file: File,
        password: Option<ArchivePassword>,
        limits: StreamLimits,
        cancel: CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(ArchiveError::InvalidDestination(
                "the target is no regular file; write to it as a stream".into(),
            ));
        }
        if metadata.len() != 0 {
            return Err(ArchiveError::InvalidDestination(
                "the target file is not empty".into(),
            ));
        }
        Self::new(
            Box::new(FileSink::new(SpaceChecked::new(file))?),
            password,
            limits,
            cancel,
        )
    }

    /// Write to `stream` in order. Nothing of what it got is taken back.
    pub fn in_stream(
        stream: impl Write + Send + 'a,
        password: Option<ArchivePassword>,
        limits: StreamLimits,
        cancel: CancellationToken,
    ) -> Result<Self, ArchiveError> {
        Self::new(Box::new(StreamSink(stream)), password, limits, cancel)
    }

    fn new(
        sink: Box<dyn Sink + Send + 'a>,
        password: Option<ArchivePassword>,
        limits: StreamLimits,
        cancel: CancellationToken,
    ) -> Result<Self, ArchiveError> {
        require_creating()?;
        cancel.check()?;
        Ok(Self {
            writer: EntryWriter::new(
                sink,
                Sizes::InHeader { held: HELD },
                ZipSizeMode::AllowZip64,
            ),
            names: HashSet::new(),
            password,
            limits,
            cancel,
            started: Instant::now(),
            read: 0,
            chunk: vec![0; CHUNK],
        })
    }

    /// The entries that are complete.
    pub fn entries(&self) -> u64 {
        self.writer.entries()
    }

    /// The bytes read for entries so far.
    pub fn bytes_read(&self) -> u64 {
        self.read
    }

    /// Add a file with everything that `reader` gives. The stop and the
    /// time are checked before and after each read. `progress` is called
    /// after each piece with the bytes read for all entries.
    ///
    /// If it fails, the entry is cut off again and another one can follow.
    /// A stream that got a part of the entry cannot be cut: every later
    /// call fails then.
    pub fn add(
        &mut self,
        entry: &NewZipEntry<'_>,
        reader: &mut dyn Read,
        progress: &mut dyn FnMut(u64),
    ) -> Result<WrittenZipEntry, AddZipEntryError> {
        let path = self.check(entry.name, false)?;
        compress::check_level(entry.compression)?;
        self.resume()?;
        let password = self.password.as_ref().map(ArchivePassword::share);
        let result = self.write(
            &record(entry, path, false, password.as_ref()),
            reader,
            progress,
        );
        if result.is_err() {
            // Tried again by the next call if it does not work.
            let _ = self.writer.recover();
        } else {
            self.names.insert(path.into());
        }
        result
    }

    /// Add a folder, whose name can end with a `/`. The folders of a file
    /// need no entry of their own.
    pub fn add_folder(&mut self, entry: &NewZipEntry<'_>) -> Result<(), AddZipEntryError> {
        let path = self.check(entry.name, true)?;
        self.resume()?;
        let name = format!("{path}/");
        let result = self.writer.write_folder(&record(entry, &name, true, None));
        if result.is_err() {
            let _ = self.writer.recover();
        } else {
            self.names.insert(path.into());
        }
        result.map_err(Into::into)
    }

    /// Write the directory. The archive is neither read back nor synced.
    pub fn finish(mut self) -> Result<ZipEntriesSummary, ArchiveError> {
        self.resume()?;
        let (_, written) = self.writer.finish(&[])?;
        Ok(ZipEntriesSummary {
            entries: written.entries,
            length: written.length,
        })
    }

    fn stop(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        remaining_time(self.started, &self.limits).map(|_| ())
    }

    /// Check the stop, and take away what a failed entry left.
    fn resume(&mut self) -> Result<(), ArchiveError> {
        self.stop()?;
        if self.writer.is_broken() {
            self.writer.recover().map_err(|error| {
                ArchiveError::Io(if error.kind() == io::ErrorKind::NotSeekable {
                    "an entry failed after a part of it was written, and the target cannot be cut back; write the ZIP again".into()
                } else {
                    format!("an entry that failed could not be cut off again: {error}")
                })
            })?;
        }
        Ok(())
    }

    /// Check the name of a new entry. Returns it without a `/` at its end.
    fn check<'n>(&self, name: &'n str, folder: bool) -> Result<&'n str, AddZipEntryError> {
        let path = if folder {
            name.strip_suffix('/').unwrap_or(name)
        } else {
            name
        };
        check_name(path).map_err(AddZipEntryError::Name)?;
        if self.names.contains(path) {
            return Err(AddZipEntryError::Duplicate);
        }
        if self.entries() >= self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("new ZIP entries".into()).into());
        }
        Ok(path)
    }

    fn write(
        &mut self,
        record: &Record<'_>,
        reader: &mut dyn Read,
        progress: &mut dyn FnMut(u64),
    ) -> Result<WrittenZipEntry, AddZipEntryError> {
        let stop = || {
            self.cancel.check()?;
            remaining_time(self.started, &self.limits).map(|_| ())
        };
        let mut size = 0_u64;
        let mut count = |read: usize| {
            size = size.saturating_add(read as u64);
            self.read = self.read.saturating_add(read as u64);
            if size > self.limits.max_entry_bytes || self.read > self.limits.max_total_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "new ZIP entry or total input size".into(),
                ));
            }
            progress(self.read);
            Ok(())
        };
        // The first piece is read before anything is written. An entry that
        // ends in it has a known size.
        let (mut filled, mut ended) = fill(&mut self.chunk, reader, &stop)?;
        count(filled)?;
        let known = ended.then_some(filled as u64);
        compress::check_memory(record.compression, known, self.limits.decoder_memory)?;
        let mut data = self.writer.start(&Record {
            size: known,
            ..*record
        })?;
        loop {
            data.write_all(&self.chunk[..filled])?;
            if ended {
                break;
            }
            (filled, ended) = fill(&mut self.chunk, reader, &stop)?;
            count(filled)?;
        }
        let written = data.finish()?;
        Ok(WrittenZipEntry {
            size: written.size,
            compressed_size: written.compressed,
        })
    }
}

/// Read until `chunk` is full or the reader ends. What the encoder gets, and
/// so the bytes of the archive, do not depend on how the reader gives them.
/// Returns how much there is, and whether that was all.
fn fill(
    chunk: &mut [u8],
    reader: &mut dyn Read,
    stop: &impl Fn() -> Result<(), ArchiveError>,
) -> Result<(usize, bool), AddZipEntryError> {
    let mut filled = 0;
    while filled < chunk.len() {
        stop()?;
        let read = reader.read(&mut chunk[filled..]);
        stop()?;
        match read {
            Ok(0) => return Ok((filled, true)),
            Ok(count) if count <= chunk.len() - filled => filled += count,
            Ok(_) => {
                return Err(AddZipEntryError::Reader(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the reader says that it gave more than it was asked for",
                )));
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(AddZipEntryError::Reader(error)),
        }
    }
    Ok((filled, false))
}

fn record<'a>(
    entry: &NewZipEntry<'a>,
    name: &'a str,
    folder: bool,
    password: Option<&'a ArchivePassword>,
) -> Record<'a> {
    let mode = entry
        .unix_mode
        .unwrap_or(if folder { 0o755 } else { 0o644 });
    Record {
        name,
        folder,
        compression: entry.compression,
        time: match entry.modified {
            Some(time) => EntryTime::from_modified(Some(time), &local_zone()),
            None => EntryTime::EARLIEST,
        },
        attributes: external_attributes(mode, folder),
        comment: entry.comment,
        password,
        size: None,
    }
}

/// The rules for the name of an entry that a program gives, the same on
/// every system: those of ArcForge for names in an archive, and nothing that
/// a program for Windows reads as another folder or disk.
fn check_name(path: &str) -> Result<(), String> {
    if path.contains('\\') {
        return Err("it has a backslash, which some programs read as a separator".into());
    }
    if matches!(path.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', ..]) {
        return Err("it starts with a drive letter".into());
    }
    match validate_archive_path(0, path, &ExtractionLimits::default()) {
        Ok(()) => Ok(()),
        Err(ArchiveError::UnsafeEntryPath { reason, .. }) => Err(reason),
        Err(error) => Err(error.to_string()),
    }
}

/// An error that a full disk gives, as ArcForge says it.
fn full(error: io::Error) -> io::Error {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
            io::Error::other(ArchiveError::InsufficientSpace {
                available: 0,
                needed: None,
                reserve: 0,
            })
        }
        _ => error,
    }
}

struct StreamSink<W>(W);

impl<W: Write> Write for StreamSink<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes).map_err(full)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush().map_err(full)
    }
}

impl<W: Write> Sink for StreamSink<W> {}

/// A file that can be cut.
trait Cut {
    fn cut(&mut self, length: u64) -> io::Result<()>;
}

impl Cut for SpaceChecked<File> {
    fn cut(&mut self, length: u64) -> io::Result<()> {
        self.get_mut().set_len(length)
    }
}

/// Gathers small writes, and changes what it holds in place.
struct FileSink<F> {
    file: F,
    /// What was not written yet, from `at` on.
    gathered: Vec<u8>,
    at: u64,
    /// The file ends at `at`, and so is its position. Not known after a
    /// write that failed.
    settled: bool,
}

impl<F: Write + Seek + Cut> FileSink<F> {
    fn new(mut file: F) -> io::Result<Self> {
        file.seek(SeekFrom::Start(0))?;
        Ok(Self {
            file,
            gathered: Vec::with_capacity(GATHERED),
            at: 0,
            settled: true,
        })
    }

    fn write_out(&mut self, bytes: &[u8]) -> io::Result<()> {
        if !self.settled {
            return Err(io::Error::other("an earlier write to the file failed"));
        }
        self.settled = false;
        self.file.write_all(bytes).map_err(full)?;
        self.at += bytes.len() as u64;
        self.settled = true;
        Ok(())
    }

    fn write_gathered(&mut self) -> io::Result<()> {
        let mut gathered = std::mem::take(&mut self.gathered);
        let result = self.write_out(&gathered);
        if result.is_ok() {
            gathered.clear();
        }
        self.gathered = gathered;
        result
    }
}

impl<F: Write + Seek + Cut> Write for FileSink<F> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.gathered.len() + bytes.len() > GATHERED {
            self.write_gathered()?;
        }
        if bytes.len() > GATHERED {
            self.write_out(bytes)?;
        } else {
            self.gathered.extend_from_slice(bytes);
        }
        Ok(bytes.len())
    }

    /// Write out what is gathered, and see that the file holds the archive
    /// and nothing more: a file that was opened to append puts a changed
    /// header at its end.
    fn flush(&mut self) -> io::Result<()> {
        self.write_gathered()?;
        self.file.flush().map_err(full)?;
        if self.file.seek(SeekFrom::End(0))? != self.at {
            return Err(io::Error::other(
                "the target file has another length than the ZIP; it was opened to append, or something else wrote to it",
            ));
        }
        Ok(())
    }
}

impl<F: Write + Seek + Cut> Sink for FileSink<F> {
    fn seeks(&self) -> bool {
        true
    }

    fn patch(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        let written = usize::try_from(self.at.saturating_sub(at))
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        let (written, gathered) = bytes.split_at(written);
        if !written.is_empty() {
            if !self.settled {
                return Err(io::Error::other("an earlier write to the file failed"));
            }
            self.settled = false;
            self.file.seek(SeekFrom::Start(at))?;
            self.file.write_all(written).map_err(full)?;
            self.file.seek(SeekFrom::Start(self.at))?;
            self.settled = true;
        }
        if !gathered.is_empty() {
            let from = usize::try_from(at.saturating_sub(self.at)).map_err(io::Error::other)?;
            self.gathered
                .get_mut(from..from + gathered.len())
                .ok_or_else(|| io::Error::other("a header is not where it was written"))?
                .copy_from_slice(gathered);
        }
        Ok(())
    }

    fn cut(&mut self, end: u64) -> io::Result<()> {
        let kept = usize::try_from(end.saturating_sub(self.at)).unwrap_or(usize::MAX);
        self.gathered.truncate(kept);
        if self.settled && end >= self.at {
            return Ok(());
        }
        self.at = self.at.min(end);
        self.settled = false;
        self.file.cut(self.at)?;
        self.file.seek(SeekFrom::Start(self.at))?;
        self.settled = true;
        Ok(())
    }
}

impl Sink for Box<dyn Sink + Send + '_> {
    fn seeks(&self) -> bool {
        (**self).seeks()
    }

    fn patch(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        (**self).patch(at, bytes)
    }

    fn cut(&mut self, end: u64) -> io::Result<()> {
        (**self).cut(end)
    }

    fn end_entry(&mut self) -> io::Result<()> {
        (**self).end_entry()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    /// A file in memory. One call in `fails` fails, or none when it is 0.
    #[derive(Default)]
    struct Disk {
        bytes: Vec<u8>,
        at: usize,
        state: u64,
        fails: u64,
        failed: bool,
    }

    impl Disk {
        fn next(&mut self) -> u64 {
            self.state ^= self.state << 13;
            self.state ^= self.state >> 7;
            self.state ^= self.state << 17;
            self.state
        }

        fn check(&mut self) -> io::Result<()> {
            if self.fails != 0 && self.next().is_multiple_of(self.fails) {
                self.failed = true;
                return Err(io::Error::other("the disk failed"));
            }
            Ok(())
        }
    }

    #[derive(Clone)]
    struct Shared(Rc<RefCell<Disk>>);

    impl Write for Shared {
        /// Takes a part of the bytes, also in a call that fails.
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let mut disk = self.0.borrow_mut();
            let count = (1 + disk.next() as usize % 70_000).min(bytes.len());
            let failed = disk.check();
            let (at, end) = (disk.at, disk.at + count);
            if disk.bytes.len() < end {
                disk.bytes.resize(end, 0);
            }
            disk.bytes[at..end].copy_from_slice(&bytes[..count]);
            disk.at = end;
            failed.map(|()| count)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.0.borrow_mut().check()
        }
    }

    impl Seek for Shared {
        fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
            let mut disk = self.0.borrow_mut();
            disk.check()?;
            disk.at = match position {
                SeekFrom::Start(at) => at as usize,
                SeekFrom::End(0) => disk.bytes.len(),
                _ => unreachable!("the sink uses no other seek"),
            };
            Ok(disk.at as u64)
        }
    }

    impl Cut for Shared {
        fn cut(&mut self, length: u64) -> io::Result<()> {
            let mut disk = self.0.borrow_mut();
            disk.check()?;
            assert!(length as usize <= disk.bytes.len(), "a cut adds nothing");
            disk.bytes.truncate(length as usize);
            Ok(())
        }
    }

    fn record(name: &str, compression: CreateCompression) -> Record<'_> {
        Record {
            name,
            folder: false,
            compression,
            time: EntryTime::EARLIEST,
            attributes: 0,
            comment: "",
            password: None,
            size: None,
        }
    }

    /// Whatever call of the file fails, the entry is cut off once the file
    /// works again, and the archive is the one that is written without it.
    #[test]
    fn a_file_that_fails_anywhere_gives_the_same_archive_after_it() {
        let data: Vec<u8> = (0..300_000_u32)
            .map(|at| (at.wrapping_mul(at) >> 7) as u8)
            .collect();
        let entries = [
            ("small", 10, CreateCompression::Stored),
            ("long", 300_000, CreateCompression::Stored),
            ("packed", 300_000, CreateCompression::Deflate { level: 1 }),
            ("empty", 0, CreateCompression::Stored),
        ];
        let mut expected = None;
        let mut failures = 0;
        for seed in 0..400_u64 {
            let disk = Rc::new(RefCell::new(Disk {
                state: 0x2545_f491_4f6c_dd1d ^ (seed << 20),
                ..Disk::default()
            }));
            let sink = FileSink::new(Shared(Rc::clone(&disk))).unwrap();
            let sizes = Sizes::InHeader { held: HELD };
            let mut writer = EntryWriter::new(sink, sizes, ZipSizeMode::AllowZip64);
            for (name, length, compression) in entries {
                loop {
                    // The first seed writes the archive without a failure.
                    disk.borrow_mut().fails = if seed == 0 { 0 } else { 4 };
                    let result = writer
                        .start(&record(name, compression))
                        .and_then(|mut output| {
                            output.write_all(&data[..length])?;
                            output.finish()
                        });
                    if result.is_ok() {
                        break;
                    }
                    assert!(disk.borrow().failed);
                    failures += 1;
                    let _ = writer.recover();
                    disk.borrow_mut().fails = 0;
                    writer.recover().unwrap();
                }
            }
            disk.borrow_mut().fails = 0;
            let (_, written) = writer.finish(&[]).unwrap();
            let bytes = std::mem::take(&mut disk.borrow_mut().bytes);
            assert_eq!(written.length, bytes.len() as u64);
            assert_eq!(written.entries, 4);
            let expected = expected.get_or_insert_with(|| bytes.clone());
            assert!(*expected == bytes, "seed {seed}");
        }
        assert!(failures > 400, "{failures}");
    }

    /// What the documentation says of the memory of LZMA.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    #[test]
    fn the_memory_of_lzma_is_known_and_grows_with_the_level() {
        let memory = |level, size| {
            let compression = CreateCompression::Lzma { level };
            crate::archive::stream::zip_encoder_memory(compression, size).unwrap() >> 20
        };
        let levels: Vec<u64> = (1..=9).map(|level| memory(level, None)).collect();
        assert!(levels.is_sorted(), "{levels:?}");
        let small = memory(9, Some(65_536));
        assert_eq!((levels[0], levels[5], levels[8], small), (8, 92, 672, 1));
    }
}
