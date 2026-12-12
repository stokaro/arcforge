use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::Arc;
use std::time::Instant;

#[cfg(unix)]
use cap_std::fs::OpenOptions;

use super::super::free_space::{check_needed, volume_space};
use super::super::source::ListedFolder;
use super::super::source::{ReadMeter, ReadSource, SourceWindow};
use super::super::temporary::{PrivateFolder, Sensitivity};
use super::super::{ArchiveError, ArchiveLimits, CancellationToken};

const READ_CHUNK: usize = 64 * 1024;
/// The metadata window is read in pieces this large, reporting after each.
const FREEZE_PIECE: usize = 1024 * 1024;
// zip 9.8.2 searches this much before the logical EOF while finding its EOCD.
const DISCOVERY_TAIL: u64 = 22 + (1 << 16);
/// A metadata window larger than this is copied to a private temporary
/// file instead of memory. An open the user started has no size limit, so
/// the copy of a directory of any size must not have to fit in memory.
const SPILL_AT: u64 = 64 * 1024 * 1024;
/// Bytes copied to the temporary file between two free-space queries.
const SPACE_CHECK: u64 = 32 * 1024 * 1024;
/// The temporary copy's bytes the reader keeps in memory at a time.
const SPILL_WINDOW: usize = 1024 * 1024;
const SPILL_NAME: &str = "directory";

#[cfg(test)]
thread_local! {
    /// A lower threshold for the opens on this thread, in tests.
    static TEST_SPILL_AT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// Copy the metadata windows this thread freezes to a file once they are
/// larger than `bytes`.
#[cfg(test)]
pub(in crate::archive) fn spill_at_for_tests(bytes: Option<u64>) {
    TEST_SPILL_AT.with(|cell| cell.set(bytes));
}

fn spill_at() -> u64 {
    #[cfg(test)]
    if let Some(bytes) = TEST_SPILL_AT.with(std::cell::Cell::get) {
        return bytes;
    }
    SPILL_AT
}

#[derive(Debug)]
struct FrozenMetadata {
    start: u64,
    bytes: FrozenBytes,
    prefix: [u8; 4],
}

/// The immutable copy of the directory and footer that the zip crate reads.
#[derive(Debug)]
enum FrozenBytes {
    Memory(Vec<u8>),
    /// In a private folder of the session, which only this user can open,
    /// and removed with the folder when this drops: when the open has read
    /// the directory, and on every failure. No other handle can open it.
    /// The folder is listed with the private copies, so a process ending
    /// on a signal removes it too.
    Spilled {
        // Declared before the folder, so the file closes before the folder
        // is removed: Windows refuses to remove an open file.
        file: File,
        len: u64,
        window_start: u64,
        window: Vec<u8>,
        _folder: ListedFolder,
    },
}

/// A new file in `folder` that nothing else can open while the copy is in
/// it: on Unix it has no name once created, and on Windows it is open
/// without sharing and deleted when it closes.
fn spill_file(folder: &PrivateFolder) -> io::Result<File> {
    #[cfg(unix)]
    {
        let file = folder
            .dir()
            .open_with(
                SPILL_NAME,
                OpenOptions::new().read(true).write(true).create_new(true),
            )?
            .into_std();
        folder.dir().remove_file(SPILL_NAME)?;
        Ok(file)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_FLAG_DELETE_ON_CLOSE`.
        const DELETE_ON_CLOSE: u32 = 0x0400_0000;
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(DELETE_ON_CLOSE)
            .open(folder.path().join(SPILL_NAME))
    }
}

impl FrozenBytes {
    /// Copy up to `buffer.len()` bytes at `offset` of the copy.
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let outside = || {
            io::Error::other(ArchiveError::InvalidArchive(
                "read outside frozen metadata".into(),
            ))
        };
        match self {
            Self::Memory(bytes) => {
                let offset = usize::try_from(offset).map_err(|_| outside())?;
                let source = bytes.get(offset..).ok_or_else(outside)?;
                let count = buffer.len().min(source.len());
                buffer[..count].copy_from_slice(&source[..count]);
                Ok(count)
            }
            Self::Spilled {
                file,
                len,
                window_start,
                window,
                ..
            } => {
                if offset > *len {
                    return Err(outside());
                }
                let held = offset >= *window_start && offset - *window_start < window.len() as u64;
                if !held {
                    let size = (*len - offset).min(SPILL_WINDOW as u64) as usize;
                    window.resize(size, 0);
                    file.seek(SeekFrom::Start(offset))?;
                    file.read_exact(window)?;
                    *window_start = offset;
                }
                let source = &window[(offset - *window_start) as usize..];
                let count = buffer.len().min(source.len());
                buffer[..count].copy_from_slice(&source[..count]);
                Ok(count)
            }
        }
    }
}

/// What a [`BudgetReader`] reads: a file through a cursor of its own, or
/// a source of several files read where they are, such as the parts of a
/// split ZIP (#491), whose positions the source translates.
#[derive(Debug)]
enum Backing {
    File(File),
    Source {
        source: Arc<dyn ReadSource>,
        position: u64,
    },
}

impl Backing {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::File(file) => file.read(buffer),
            Self::Source { source, position } => {
                let count = source
                    .read_at(*position, buffer)
                    .map_err(io::Error::other)?;
                // A source that returned more than asked for would break
                // the bounds every read relies on.
                if count > buffer.len() {
                    return Err(io::Error::other(ArchiveError::InvalidArchive(
                        "a source returned more bytes than requested".into(),
                    )));
                }
                *position = position.checked_add(count as u64).ok_or_else(|| {
                    io::Error::other(ArchiveError::InvalidArchive(
                        "a read passed the largest offset".into(),
                    ))
                })?;
                Ok(count)
            }
        }
    }

    fn seek_to(&mut self, offset: u64) -> io::Result<u64> {
        match self {
            Self::File(file) => file.seek(SeekFrom::Start(offset)),
            Self::Source { position, .. } => {
                *position = offset;
                Ok(offset)
            }
        }
    }
}

/// One operation owns one fresh file cursor. Cloned identity handles never read it.
/// Positions count from `base`, where the archive starts in the file, and
/// never reach past `base + len`.
#[derive(Debug)]
pub(in crate::archive) struct BudgetReader {
    backing: Backing,
    base: u64,
    meter: Option<ReadMeter>,
    len: u64,
    position: u64,
    logical_len: u64,
    comment_length_offset: Option<u64>,
    /// Offsets of extra-field tags the directory view shows as an unknown
    /// field.
    hidden_tags: Vec<u64>,
    frozen: Option<FrozenMetadata>,
    bytes_read: u64,
    max_read: u64,
    started: Instant,
    timeout: std::time::Duration,
    cancel: CancellationToken,
}

impl BudgetReader {
    /// A reader of `window` of `file`, counting its reads into `meter`.
    pub fn windowed(
        file: File,
        window: SourceWindow,
        meter: Option<ReadMeter>,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Self {
        let len = window.len();
        Self {
            backing: Backing::File(file),
            base: window.start(),
            meter,
            len,
            position: 0,
            logical_len: len,
            comment_length_offset: None,
            hidden_tags: Vec::new(),
            frozen: None,
            bytes_read: 0,
            max_read: limits.max_read_bytes,
            started: Instant::now(),
            timeout: limits.operation_timeout,
            cancel: cancel.clone(),
        }
    }

    /// A reader of all of `source`, which it reads where its bytes are,
    /// counting its reads into `meter`.
    pub fn over_source(
        source: Arc<dyn ReadSource>,
        meter: Option<ReadMeter>,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Self {
        let len = source.len();
        Self {
            backing: Backing::Source {
                source,
                position: 0,
            },
            base: 0,
            meter,
            len,
            position: 0,
            logical_len: len,
            comment_length_offset: None,
            hidden_tags: Vec::new(),
            frozen: None,
            bytes_read: 0,
            max_read: limits.max_read_bytes,
            started: Instant::now(),
            timeout: limits.operation_timeout,
            cancel: cancel.clone(),
        }
    }

    /// The file the reader reads, when it reads one file.
    pub fn file(&self) -> Option<&File> {
        match &self.backing {
            Backing::File(file) => Some(file),
            Backing::Source { .. } => None,
        }
    }

    /// The file the reader reads, for a format that is only ever read from
    /// one file, as 7z is; refused for a reader of a source.
    pub fn one_file(&self) -> Result<&File, ArchiveError> {
        self.file().ok_or_else(|| {
            ArchiveError::Unsupported("this archive is read from more than one file".into())
        })
    }

    /// The source the reader reads, when it reads one of several files.
    pub fn source(&self) -> Option<&Arc<dyn ReadSource>> {
        match &self.backing {
            Backing::File(_) => None,
            Backing::Source { source, .. } => Some(source),
        }
    }

    pub fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self.started.elapsed() >= self.timeout {
            return Err(ArchiveError::LimitExceeded("operation time budget".into()));
        }
        Ok(())
    }

    /// Share the physical archive read budget with the staged-output checks.
    pub fn account_archive_reads(&mut self, count: u64) -> Result<(), ArchiveError> {
        self.bytes_read = self
            .bytes_read
            .checked_add(count)
            .filter(|&total| total <= self.max_read)
            .ok_or_else(|| ArchiveError::LimitExceeded("actual archive bytes read".into()))?;
        Ok(())
    }

    pub fn remaining_time(&self) -> std::time::Duration {
        self.timeout.saturating_sub(self.started.elapsed())
    }

    pub fn bytes_read(&self) -> u64 {
        self.bytes_read
    }

    /// The length of the archive this reader reads.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Freeze only the bounded directory/footer and the dependency's small
    /// discovery window. A second preflight must validate this exact copy before
    /// exposing it to the dependency: the source can change during this copy.
    /// `copied` sees each piece with its offset, in order, as it is copied,
    /// so a caller can hash the frozen bytes without reading them again.
    /// `progress` receives the bytes copied and the window's size.
    pub fn freeze_metadata(
        &mut self,
        directory_offset: u64,
        eocd_offset: u64,
        copied: &mut dyn FnMut(u64, &[u8]),
        progress: &dyn Fn(u64, u64),
    ) -> Result<(), ArchiveError> {
        self.check()?;
        let discovery_start = (eocd_offset + 22).saturating_sub(DISCOVERY_TAIL);
        let start = directory_offset.min(discovery_start);
        let bytes = if self.len - start > spill_at() {
            self.spill(start, copied, progress)?
        } else {
            let size = usize::try_from(self.len - start)
                .map_err(|_| ArchiveError::LimitExceeded("frozen metadata window".into()))?;
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(size).map_err(|_| {
                ArchiveError::LimitExceeded("could not reserve bounded metadata window".into())
            })?;
            bytes.resize(size, 0);
            self.seek(SeekFrom::Start(start))?;
            let mut done = 0_u64;
            for piece in bytes.chunks_mut(FREEZE_PIECE) {
                self.read_exact(piece)?;
                copied(start + done, piece);
                done += piece.len() as u64;
                progress(done, size as u64);
            }
            FrozenBytes::Memory(bytes)
        };
        let mut prefix = [0; 4];
        self.read_at(0, &mut prefix)?;
        self.frozen = Some(FrozenMetadata {
            start,
            bytes,
            prefix,
        });
        Ok(())
    }

    /// Copy the window from `start` to the end of the file to a private
    /// temporary file, keeping the volume's free-space reserve. A ZIP inside
    /// an encrypted archive is read from a decrypted copy, so the folder is
    /// always marked sensitive.
    fn spill(
        &mut self,
        start: u64,
        observe: &mut dyn FnMut(u64, &[u8]),
        progress: &dyn Fn(u64, u64),
    ) -> Result<FrozenBytes, ArchiveError> {
        let size = self.len - start;
        let (folder, mut file) =
            ListedFolder::create("zip-directory", Sensitivity::Sensitive, spill_file)?;
        check_needed(volume_space(&file), size)?;
        self.seek(SeekFrom::Start(start))?;
        let mut piece = vec![0; FREEZE_PIECE];
        let mut copied = 0_u64;
        let mut unchecked = 0_u64;
        while copied < size {
            let take = (size - copied).min(FREEZE_PIECE as u64) as usize;
            self.read_exact(&mut piece[..take])?;
            observe(start + copied, &piece[..take]);
            file.write_all(&piece[..take])?;
            copied += take as u64;
            unchecked += take as u64;
            if unchecked >= SPACE_CHECK {
                unchecked = 0;
                check_needed(volume_space(&file), size - copied)?;
            }
            progress(copied, size);
        }
        Ok(FrozenBytes::Spilled {
            file,
            len: size,
            window_start: 0,
            window: Vec::new(),
            _folder: folder,
        })
    }

    /// Subsequent checks must observe the actual file, never the frozen copy.
    pub fn resume_file_reads(&mut self) -> Result<(), ArchiveError> {
        self.frozen = None;
        self.full_view();
        self.backing.seek_to(self.physical(self.position)?)?;
        self.check()
    }

    /// Discovery receives the already validated EOCD with its comment omitted.
    /// Otherwise an EOCD-looking sequence inside the opaque archive comment can
    /// make the dependency discover an un-preflighted ZIP64 allocation candidate.
    /// Original comment bytes remain in our evidence and metadata fingerprint.
    pub fn directory_view(&mut self, eocd_offset: u64) {
        self.logical_len = eocd_offset + 22;
        self.comment_length_offset = Some(eocd_offset + 20);
    }

    /// Until the next call, or the end of the directory view, show the
    /// 2-byte extra-field tags at these offsets as `0xffff`, which no field
    /// has.
    pub fn hide_tags(&mut self, offsets: Vec<u64>) {
        self.hidden_tags = offsets;
    }

    fn full_view(&mut self) {
        self.logical_len = self.len;
        self.comment_length_offset = None;
        self.hidden_tags.clear();
    }

    /// The file offset of archive offset `offset`.
    fn physical(&self, offset: u64) -> Result<u64, ArchiveError> {
        self.base
            .checked_add(offset)
            .ok_or_else(|| ArchiveError::InvalidArchive("archive offset overflows".into()))
    }

    pub fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> Result<(), ArchiveError> {
        self.seek(SeekFrom::Start(offset))?;
        self.read_exact(buffer)?;
        Ok(())
    }
}

impl Read for BudgetReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.check().map_err(io::Error::other)?;
        if buffer.is_empty() || self.position >= self.logical_len {
            return Ok(0);
        }
        let count = buffer
            .len()
            .min(READ_CHUNK)
            .min(usize::try_from(self.logical_len - self.position).unwrap_or(usize::MAX));
        let count = if let Some(frozen) = &mut self.frozen {
            if self.position >= frozen.start {
                frozen
                    .bytes
                    .read_at(self.position - frozen.start, &mut buffer[..count])?
            } else if self.position < 4 {
                let source = &frozen.prefix[self.position as usize..];
                let count = count.min(source.len());
                buffer[..count].copy_from_slice(&source[..count]);
                count
            } else {
                return Err(io::Error::other(ArchiveError::InvalidArchive(
                    "dependency read outside the bounded frozen metadata window".into(),
                )));
            }
        } else {
            let remaining = self.max_read.saturating_sub(self.bytes_read);
            if remaining == 0 {
                return Err(io::Error::other(ArchiveError::LimitExceeded(
                    "actual input bytes read".into(),
                )));
            }
            let count = count.min(usize::try_from(remaining).unwrap_or(usize::MAX));
            let count = self.backing.read(&mut buffer[..count])?;
            self.bytes_read += count as u64;
            if let Some(meter) = &self.meter {
                meter.add(count as u64);
            }
            count
        };
        if let Some(comment) = self.comment_length_offset {
            for offset in [comment, comment + 1] {
                if offset >= self.position && offset - self.position < count as u64 {
                    buffer[(offset - self.position) as usize] = 0;
                }
            }
        }
        for &tag in &self.hidden_tags {
            for offset in [tag, tag + 1] {
                if offset >= self.position && offset - self.position < count as u64 {
                    buffer[(offset - self.position) as usize] = 0xff;
                }
            }
        }
        self.position += count as u64;
        self.check().map_err(io::Error::other)?;
        Ok(count)
    }
}

impl Seek for BudgetReader {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        self.check().map_err(io::Error::other)?;
        let offset = match target {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(delta) => self.logical_len.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
        }
        .filter(|offset| *offset <= self.logical_len)
        .ok_or_else(|| {
            io::Error::other(ArchiveError::InvalidArchive(
                "seek is outside the source file".into(),
            ))
        })?;
        if self.frozen.is_none() {
            let physical = self.physical(offset).map_err(io::Error::other)?;
            if self.backing.seek_to(physical)? != physical {
                return Err(io::Error::other(ArchiveError::SourceChanged));
            }
        }
        self.position = offset;
        Ok(self.position)
    }
}
