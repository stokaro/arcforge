use std::fmt;
use std::fs::File;
use std::io::{Read, Write};
use std::time::SystemTime;

use arcforge_core::archive::{
    AddZipEntryError, ArchivePassword, CreateCompression, NewZipEntry, ZIP_BZIP2_LEVELS,
    ZIP_DEFLATE_LEVELS, ZIP_LZMA_LEVELS, ZIP_ZSTD_LEVELS, ZipEntries,
};

use crate::error::{Error, ErrorCode, Result};
use crate::job::{Job, Phase, Progress, Reporter};

/// How the data of an entry is compressed.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum ZipMethod {
    /// Not compressed, for data that is compressed already, such as a JPEG.
    /// For such data in a [stream](ZipWriter::stream), use Deflate at level 0.
    Stored,
    /// Deflate, which every program reads. Levels 0 to 9, 6 without one.
    /// Level 0 does not compress. The data is in blocks that say how long
    /// they are, 5 bytes for each 32 KiB or so. A program that takes a ZIP
    /// from start to end, such as one for Android or with `ZipInputStream` of
    /// Java, finds the end of an entry of any size by them.
    #[default]
    Deflate,
    /// bzip2. Levels 1 to 9, 9 without one. 7-Zip, Info-ZIP and Python read
    /// it, and few other programs.
    Bzip2,
    /// LZMA. Levels 1 to 9, 6 without one. 7-Zip and Python read it, and few
    /// other programs. It takes 8 MiB of memory at level 1, 92 MiB at
    /// level 6 and 672 MiB at level 9, and at most a few for an entry of up to
    /// 64 KiB. [`Limits::max_memory_bytes`](crate::Limits::max_memory_bytes)
    /// bounds it.
    Lzma,
    /// Zstandard (method 93). Levels 1 to 3 select Fast, Better and Best.
    /// The default is 1. The memory limits are 3, 7 and 9 MiB respectively.
    /// Readers without Zstandard support cannot extract these entries.
    Zstd,
}

/// How to write a ZIP with [`ZipWriter`].
#[non_exhaustive]
#[derive(Clone, Default)]
pub struct ZipOptions {
    /// Encrypt every file with AES-256 under this password. The names stay
    /// readable. The same input gives other bytes each time then.
    pub password: Option<String>,
}

impl ZipOptions {
    pub fn with_password(mut self, password: impl Into<String>) -> Self {
        self.password = Some(password.into());
        self
    }
}

impl fmt::Debug for ZipOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ZipOptions")
            .field("password", &self.password.as_ref().map(|_| "…"))
            .finish()
    }
}

/// What an entry of a ZIP has besides its name and its data.
#[non_exhaustive]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct EntryOptions {
    /// Not used for a folder.
    pub method: ZipMethod,
    /// The level of the method, or its default when `None`.
    pub level: Option<u8>,
    /// When the data was changed. ZIP has a local time from 1980 to 2107,
    /// which is written in the time zone of this computer, and a field beside
    /// it with the UTC time from 1970 to January 2038. A time before 1980
    /// becomes 1 January 1980 in the first one, and one after 2107 the last
    /// second that it has, 23:59:58 on 31 December 2107; the UTC time stays
    /// exact where it fits. Without a time an entry gets 1 January 1980 on
    /// every computer.
    pub modified: Option<SystemTime>,
    /// The Unix permission bits, or 644 for a file and 755 for a folder.
    pub unix_mode: Option<u32>,
    /// A comment, which few programs show. The name and the comment have
    /// about 64 KiB together.
    pub comment: Option<String>,
}

impl EntryOptions {
    pub fn with_method(mut self, method: ZipMethod) -> Self {
        self.method = method;
        self
    }

    pub fn with_level(mut self, level: u8) -> Self {
        self.level = Some(level);
        self
    }

    pub fn with_modified(mut self, modified: SystemTime) -> Self {
        self.modified = Some(modified);
        self
    }

    pub fn with_unix_mode(mut self, mode: u32) -> Self {
        self.unix_mode = Some(mode);
        self
    }

    pub fn with_comment(mut self, comment: impl Into<String>) -> Self {
        self.comment = Some(comment.into());
        self
    }

    fn compression(&self) -> Result<CreateCompression> {
        let (levels, default) = match self.method {
            ZipMethod::Stored => return Ok(CreateCompression::Stored),
            ZipMethod::Deflate => (0..=*ZIP_DEFLATE_LEVELS.end(), 6),
            ZipMethod::Bzip2 => (ZIP_BZIP2_LEVELS, 9),
            ZipMethod::Lzma => (ZIP_LZMA_LEVELS, 6),
            ZipMethod::Zstd => (ZIP_ZSTD_LEVELS, 1),
        };
        let level = self.level.unwrap_or(default);
        if !levels.contains(&level) {
            return Err(Error::invalid(format!(
                "the level of {:?} is from {} to {}",
                self.method,
                levels.start(),
                levels.end()
            )));
        }
        Ok(match self.method {
            ZipMethod::Bzip2 => CreateCompression::Bzip2 { level },
            ZipMethod::Lzma => CreateCompression::Lzma { level },
            ZipMethod::Zstd => CreateCompression::Zstd { level },
            ZipMethod::Deflate => CreateCompression::Deflate { level },
            ZipMethod::Stored => CreateCompression::Stored,
        })
    }

    fn entry<'a>(&'a self, name: &'a str) -> Result<NewZipEntry<'a>> {
        let mut entry = NewZipEntry::new(name, self.compression()?);
        entry.modified = self.modified;
        entry.unix_mode = self.unix_mode;
        entry.comment = self.comment.as_deref().unwrap_or_default();
        Ok(entry)
    }
}

/// An entry that [`ZipWriter::add`] wrote.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AddedEntry {
    /// The bytes the reader gave.
    pub size: u64,
    /// The bytes they take in the archive.
    pub compressed_size: u64,
}

/// The result of [`ZipWriter::finish`].
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ZipSummary {
    /// Files and folders.
    pub entries: u64,
    /// The size of the archive.
    pub bytes_written: u64,
}

/// Writes a ZIP to an open file or a stream, one entry at a time, from
/// readers.
///
/// [`create`](crate::create) is for files on a disk: it checks the finished
/// archive and puts it in its place. This is for a program that has its data
/// elsewhere, or wants no path for the archive. It can remove the name of the
/// file at once, and nothing stays behind if it is killed.
///
/// ```
/// use std::io::{Seek, SeekFrom};
/// use arcforge_sdk::{EntryOptions, ErrorCode, Job, ZipMethod, ZipOptions, ZipWriter};
///
/// let job = Job::new();
/// let mut zip = ZipWriter::new(tempfile::tempfile()?, &ZipOptions::default(), &job)?;
/// zip.add("2026/Invoice.txt", &b"42 EUR"[..], &EntryOptions::default())?;
/// let photo = EntryOptions::default().with_method(ZipMethod::Stored);
/// zip.add("2026/Photo.jpg", &b"JPEG data"[..], &photo)?;
///
/// // A name that is there already, or a reader that fails, costs only its entry.
/// let again = zip.add("2026/Photo.jpg", &b"another"[..], &photo).unwrap_err();
/// assert_eq!(again.code(), ErrorCode::DuplicateName);
///
/// let (mut file, summary) = zip.finish()?;
/// assert_eq!(summary.entries, 2);
/// // The writer can leave the position of the file anywhere.
/// file.seek(SeekFrom::Start(0))?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Names
///
/// A name is a path with `/` between its parts, in UTF-8. These are refused
/// with [`ErrorCode::InvalidName`], on every system the same:
///
/// - an empty name or an empty part, such as `/a`, `a//b` or `a/`
/// - `.` and `..` as a part
/// - a backslash or a zero byte anywhere, and a drive letter with a colon at
///   the start, such as `C:/a`
/// - more than 4096 bytes, or more than 64 parts
/// - the part `._.`, where macOS keeps the data of a folder, and the names of
///   ArcForge's temporary folders
///
/// A name can still be one that some system cannot hold, such as `10:30.txt`
/// on Windows, or a file with the name of a folder of another entry. Two names that differ in case or in their Unicode form are two
/// entries.
///
/// # What is written
///
/// Every entry is read once and written as it comes, so its size need not be
/// known, and the memory does not grow with it. The archive keeps about 100
/// bytes and the name of each entry. In a file, the sizes and the checksum of
/// an entry are in its local header, which programs that read a ZIP from
/// start to end need. In a stream that holds for entries whose compressed
/// data has at most 64 KiB, and a larger one has them behind its data.
/// ZIP64 is used where the sizes, the offsets or the count need it. Without
/// a password the same calls give the same bytes.
///
/// # Errors, and what follows them
///
/// The codes of [`add`](Self::add) say who failed:
///
/// | Code | What failed |
/// | --- | --- |
/// | [`ReaderFailed`](ErrorCode::ReaderFailed) | The reader. Its error is the [source](std::error::Error::source) of this one |
/// | [`Io`](ErrorCode::Io) | A write to the file or the stream |
/// | [`InsufficientSpace`](ErrorCode::InsufficientSpace) | The disk of the target is full, or would keep less than its [reserve](Self::new) free |
/// | [`InvalidName`](ErrorCode::InvalidName) | The name breaks a rule above |
/// | [`DuplicateName`](ErrorCode::DuplicateName) | An entry has the name already |
/// | [`InvalidArgument`](ErrorCode::InvalidArgument) | An option, such as the level, or a comment that is too long |
/// | [`LimitExceeded`](ErrorCode::LimitExceeded), [`MemoryNeeded`](ErrorCode::MemoryNeeded) | A limit of the job |
/// | [`Canceled`](ErrorCode::Canceled) | The job was canceled |
///
/// A failed entry does not end the archive. In a file it is cut off again,
/// and the next call goes on after the entries before it. Nothing is taken
/// back from a stream: if a part of the entry was written there, every later
/// call fails, and the ZIP has to be written again.
///
/// The archive is complete when [`finish`](Self::finish) returned without an
/// error, and not before. After an error of `finish`, after a stop, or when
/// the writer is dropped, the file holds no complete ZIP.
///
/// # Stopping
///
/// The job is checked before and after each read. A read that waits inside
/// the reader ends only when the reader returns. The limits of the job count
/// all entries of the archive together, without those that failed, and its
/// time runs from [`new`](Self::new) on.
pub struct ZipWriter<W: Write> {
    zip: ZipEntries<W>,
    reporter: Reporter,
}

impl ZipWriter<File> {
    /// Write to `file`, an empty file that is open for writing.
    /// [`finish`](Self::finish) gives it back. One that is open only for
    /// reading, or was opened with [`append`](std::fs::OpenOptions::append),
    /// is refused with [`ErrorCode::InvalidArgument`]: the system puts every
    /// write to the end of the latter. The writer keeps a part of the disk
    /// free, as an extraction does: 256 MiB, or a twentieth of a disk under
    /// 5 GiB.
    ///
    /// The writer does not use the position of the file, so the program can
    /// read from a [clone](File::try_clone) meanwhile, and it can leave the
    /// position anywhere. Nothing else may write to the file until `finish`
    /// returned. When the file is open for reading too, `finish` looks at
    /// both ends of every entry again and fails with [`ErrorCode::Io`] if
    /// something else changed one of them.
    pub fn new(file: File, options: &ZipOptions, job: &Job) -> Result<Self> {
        Ok(Self {
            zip: ZipEntries::in_file(
                file,
                password(options)?,
                job.limits().streaming(),
                job.token().clone(),
            )?,
            reporter: job.reporter(),
        })
    }
}

impl<W: Write> ZipWriter<W> {
    /// Write to `stream`, which gets the archive from its start to its end,
    /// such as a pipe, a socket or a `Vec`. [`finish`](Self::finish) gives it
    /// back.
    ///
    /// Use [`ZipMethod::Deflate`] for the entries if the reader may be a
    /// program that takes a ZIP from start to end, too, such as one with
    /// `ZipInputStream` of Java. It refuses a [`Stored`](ZipMethod::Stored)
    /// entry of more than 64 KiB, whose size comes only behind its data. For
    /// data that is compressed already, Deflate has level 0.
    pub fn stream(stream: W, options: &ZipOptions, job: &Job) -> Result<Self> {
        Ok(Self {
            zip: ZipEntries::in_stream(
                stream,
                password(options)?,
                job.limits().streaming(),
                job.token().clone(),
            )?,
            reporter: job.reporter(),
        })
    }

    /// Add the file `name` with everything that `reader` gives.
    pub fn add(
        &mut self,
        name: &str,
        mut reader: impl Read,
        options: &EntryOptions,
    ) -> Result<AddedEntry> {
        let entry = options.entry(name)?;
        let entries = self.zip.entries();
        let reporter = &self.reporter;
        let written = self
            .zip
            .add(&entry, &mut reader, &mut |bytes| {
                reporter.report(Progress::new(Phase::Writing, (entries, 0), (bytes, 0)));
            })
            .map_err(|error| refused(name, error))?;
        Ok(AddedEntry {
            size: written.size,
            compressed_size: written.compressed_size,
        })
    }

    /// Add the empty folder `name`, with or without a `/` at its end. The
    /// folders in the name of a file need no entry of their own.
    pub fn add_folder(&mut self, name: &str, options: &EntryOptions) -> Result<()> {
        self.zip
            .add_folder(&options.entry(name)?)
            .map_err(|error| refused(name, error))
    }

    /// Write the list of the entries, which completes the archive, and give
    /// the file or the stream back. A ZIP without entries is one, too. The
    /// archive is neither read back nor synced to the disk: use
    /// [`File::sync_all`] or [`Archive::test`](crate::Archive::test) for that.
    pub fn finish(self) -> Result<(W, ZipSummary)> {
        let bytes = self.zip.bytes_read();
        let (target, written) = self.zip.finish().map_err(space)?;
        self.reporter.report(Progress::new(
            Phase::Writing,
            (written.entries, written.entries),
            (bytes, bytes),
        ));
        Ok((
            target,
            ZipSummary {
                entries: written.entries,
                bytes_written: written.length,
            },
        ))
    }
}

impl<W: Write> fmt::Debug for ZipWriter<W> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ZipWriter")
            .field("entries", &self.zip.entries())
            .finish_non_exhaustive()
    }
}

fn password(options: &ZipOptions) -> Result<Option<ArchivePassword>> {
    options
        .password
        .as_ref()
        .map(|text| {
            ArchivePassword::new(text.clone())
                .ok_or_else(|| Error::invalid("the password is empty"))
        })
        .transpose()
}

fn refused(name: &str, error: AddZipEntryError) -> Error {
    match error {
        AddZipEntryError::Name(reason) => Error::new(
            ErrorCode::InvalidName,
            format!("{name:?} cannot be the name of an entry: {reason}"),
        ),
        AddZipEntryError::Duplicate => Error::new(
            ErrorCode::DuplicateName,
            format!("the ZIP already has an entry {name:?}"),
        ),
        AddZipEntryError::Reader(error) => Error::of_reader(name, error),
        AddZipEntryError::Archive(error) => space(error),
        // The name alone has a lower limit, so the comment is what is long.
        _ => Error::invalid(
            "the name and the comment of an entry have about 64 KiB together, and these are longer",
        ),
    }
}

/// `error` of the core. A disk that said itself that it is full has no
/// numbers to name.
fn space(error: arcforge_core::archive::ArchiveError) -> Error {
    use arcforge_core::archive::ArchiveError;
    match error {
        ArchiveError::InsufficientSpace { reserve: 0, .. } => Error::new(
            ErrorCode::InsufficientSpace,
            "the disk that the ZIP is written to is full",
        ),
        ArchiveError::EncoderMemoryNeeded { needed, limit } => Error::new(
            ErrorCode::MemoryNeeded,
            format!(
                "the method needs {needed} bytes of memory at this level, and {} are allowed or free",
                limit.bytes()
            ),
        ),
        error => error.into(),
    }
}
