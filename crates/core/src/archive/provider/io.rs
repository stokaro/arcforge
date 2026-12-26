use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::Arc;
use std::time::Instant;

#[cfg(unix)]
use cap_std::fs::OpenOptions;

use super::super::free_space::{check_needed, volume_space};
use super::super::source::ListedFolder;
use super::super::source::{ReadMeter, ReadSource, SourceWindow};
use super::super::stream::is_padding;
use super::super::temporary::{PrivateFolder, Sensitivity};
use super::super::{ArchiveError, ArchiveLimits, CancellationToken};

const READ_CHUNK: usize = 64 * 1024;
/// The most bytes [`BudgetReader::prefetch`] keeps.
pub(super) const PREFETCH_MAX: u64 = 64 * 1024;
/// The metadata window is read in pieces this large, reporting after each.
const FREEZE_PIECE: usize = 1024 * 1024;
// zip 9.10.1 searches this much before the logical EOF while finding its EOCD.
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

/// What a [`BudgetReader`] reads: a file, or a source of several files
/// read where they are, such as the parts of a split ZIP (#491), whose
/// positions the source translates. Every read names its offset, so a seek
/// costs no call.
#[derive(Debug)]
enum Backing {
    File(File),
    Source(Arc<dyn ReadSource>),
}

impl Backing {
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let count = match self {
            Self::File(file) => loop {
                match file_read_at(file, buffer, offset) {
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    result => break result?,
                }
            },
            Self::Source(source) => source.read_at(offset, buffer).map_err(io::Error::other)?,
        };
        // A source that returned more than asked for would break the
        // bounds every read relies on.
        if count > buffer.len() {
            return Err(io::Error::other(ArchiveError::InvalidArchive(
                "a source returned more bytes than requested".into(),
            )));
        }
        Ok(count)
    }
}

/// Read at `offset` without a cursor.
#[cfg(unix)]
fn file_read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buffer, offset)
}

/// Read at `offset`. Windows moves the handle's position too, which no
/// reader of this handle relies on.
#[cfg(windows)]
fn file_read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buffer, offset)
}

#[cfg(not(any(unix, windows)))]
fn file_read_at(mut file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    file.seek(SeekFrom::Start(offset))?;
    file.read(buffer)
}

/// One operation owns one reader. Positions count from `base`, where the
/// archive starts in the file, and never reach past `base + len`. Each read
/// names its offset, so a seek costs no call.
#[derive(Debug)]
pub(in crate::archive) struct BudgetReader {
    backing: Backing,
    base: u64,
    /// Bytes read at once for the reads after them, from the archive offset
    /// `held_at` ([`Self::prefetch`]).
    held: Vec<u8>,
    held_at: u64,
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
            held: Vec::new(),
            held_at: 0,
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
            backing: Backing::Source(source),
            base: 0,
            held: Vec::new(),
            held_at: 0,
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
            Backing::Source(_) => None,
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
            Backing::Source(source) => Some(source),
        }
    }

    pub fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self.started.elapsed() >= self.timeout {
            return Err(ArchiveError::LimitExceeded("operation time budget".into()));
        }
        Ok(())
    }

    /// What cancels this reader, for a decoder that can work for long
    /// between two reads.
    pub fn cancellation(&self) -> CancellationToken {
        self.cancel.clone()
    }

    /// Whether nothing but padding is in the archive from `at` on. What is
    /// there is read up to the first other byte.
    pub fn ends_in_padding(&mut self, at: u64) -> Result<bool, ArchiveError> {
        self.seek(SeekFrom::Start(at))?;
        let mut buffer = vec![0; 16 * 1024];
        loop {
            self.check()?;
            let read = self.read(&mut buffer)?;
            if read == 0 {
                return Ok(true);
            }
            if !buffer[..read].iter().all(|&byte| is_padding(byte)) {
                return Ok(false);
            }
        }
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

    /// Read as if the source had only its first `len` bytes.
    pub fn show_only(&mut self, len: u64) {
        self.len = len;
        self.logical_len = len;
        self.forget_prefetched();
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
        self.forget_prefetched();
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

    /// Read up to `len` bytes at `offset` in one call and keep them, so the
    /// reads of them that follow, such as a local header's fixed part, name
    /// and extra field, or a small entry's header, data and descriptor,
    /// cost no call. They count as read once, here. Nothing is kept beyond
    /// [`PREFETCH_MAX`], the read limit, or under a frozen view. The bytes
    /// are what the file held at this read: a caller that must see the file
    /// again later calls [`Self::forget_prefetched`] first, and every check
    /// of the source does.
    pub fn prefetch(&mut self, offset: u64, len: u64) -> Result<(), ArchiveError> {
        self.held.clear();
        self.check()?;
        if self.frozen.is_some() || offset >= self.logical_len {
            return Ok(());
        }
        let len = len.min(self.logical_len - offset);
        let remaining = self.max_read.saturating_sub(self.bytes_read);
        if len == 0 || len > PREFETCH_MAX || len > remaining {
            return Ok(());
        }
        let physical = self.physical(offset)?;
        self.held.resize(len as usize, 0);
        let count = self.backing.read_at(physical, &mut self.held)?;
        self.held.truncate(count);
        self.held_at = offset;
        self.bytes_read += count as u64;
        if let Some(meter) = &self.meter {
            meter.add(count as u64);
        }
        self.check()
    }

    pub(super) fn prefetched(&self, offset: u64, len: u64) -> Option<&[u8]> {
        let len = usize::try_from(len).ok()?;
        let start = usize::try_from(offset.checked_sub(self.held_at)?).ok()?;
        self.held.get(start..start.checked_add(len)?)
    }

    /// Drop the bytes [`Self::prefetch`] kept: the reads after this come
    /// from the file.
    pub fn forget_prefetched(&mut self) {
        self.held.clear();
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
        } else if let Some(held) = self
            .position
            .checked_sub(self.held_at)
            .and_then(|offset| usize::try_from(offset).ok())
            .and_then(|offset| self.held.get(offset..))
            .filter(|held| !held.is_empty())
        {
            let count = count.min(held.len());
            buffer[..count].copy_from_slice(&held[..count]);
            count
        } else {
            let remaining = self.max_read.saturating_sub(self.bytes_read);
            if remaining == 0 {
                return Err(io::Error::other(ArchiveError::LimitExceeded(
                    "actual input bytes read".into(),
                )));
            }
            let count = count.min(usize::try_from(remaining).unwrap_or(usize::MAX));
            let physical = self.physical(self.position).map_err(io::Error::other)?;
            let count = self.backing.read_at(physical, &mut buffer[..count])?;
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
        self.physical(offset).map_err(io::Error::other)?;
        self.position = offset;
        Ok(self.position)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Seek, SeekFrom, Write};

    use super::super::super::source::SourceWindow;
    use super::super::super::{ArchiveLimits, CancellationToken};
    use super::{BudgetReader, PREFETCH_MAX};

    /// A file of `bytes` that the test can write to and remove.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(name: &str, bytes: &[u8]) -> (Self, std::fs::File) {
            let path = std::env::temp_dir().join(format!(
                "arcforge-budget-reader-{}-{name}",
                std::process::id()
            ));
            std::fs::write(&path, bytes).unwrap();
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
                .unwrap();
            (Self(path), file)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn reader(file: std::fs::File, len: u64, max_read_bytes: u64) -> BudgetReader {
        BudgetReader::windowed(
            file,
            SourceWindow::whole(len),
            None,
            &ArchiveLimits {
                max_read_bytes,
                ..ArchiveLimits::user_started()
            },
            &CancellationToken::new(),
        )
    }

    #[test]
    fn prefetched_bytes_are_read_once_and_forgotten_for_the_file() {
        let (_scratch, mut file) = Scratch::new("kept", b"0123456789");
        let mut reader = reader(file.try_clone().unwrap(), 10, u64::MAX);
        reader.prefetch(2, 6).unwrap();
        assert_eq!(reader.bytes_read(), 6);
        // The file changes after the prefetch: the kept bytes are what it
        // held then, and reading them costs nothing more.
        file.seek(SeekFrom::Start(0)).unwrap();
        file.write_all(b"abcdefghij").unwrap();
        let mut kept = [0; 4];
        reader.read_at(3, &mut kept).unwrap();
        assert_eq!(&kept, b"3456");
        assert_eq!(reader.bytes_read(), 6);
        // Past the kept bytes, and after they are forgotten, reads come
        // from the file.
        let mut after = [0; 3];
        reader.read_at(7, &mut after).unwrap();
        assert_eq!(&after, b"7ij");
        reader.forget_prefetched();
        reader.read_at(3, &mut kept).unwrap();
        assert_eq!(&kept, b"defg");
        assert_eq!(reader.bytes_read(), 6 + 2 + 4);
    }

    #[test]
    fn a_prefetch_keeps_nothing_beyond_its_bound_or_the_read_limit() {
        let (_scratch, file) = Scratch::new("bound", &vec![7; PREFETCH_MAX as usize + 1]);
        let len = PREFETCH_MAX + 1;
        let mut unlimited = reader(file.try_clone().unwrap(), len, u64::MAX);
        unlimited.prefetch(0, len).unwrap();
        assert_eq!(unlimited.bytes_read(), 0);
        let mut limited = reader(file, len, 10);
        limited.prefetch(0, 11).unwrap();
        assert_eq!(limited.bytes_read(), 0);
        let mut byte = [0];
        limited.seek(SeekFrom::Start(0)).unwrap();
        limited.read_exact(&mut byte).unwrap();
        assert_eq!(limited.bytes_read(), 1);
    }
}
