//! Owned read sources, structural detection, sidecar resolution and the
//! aggregate traversal budget (#53).
//!
//! A [`ReadSource`] is a bounded, positional, read-only view of bytes with
//! an identity that says where they come from. Three kinds exist:
//!
//! - [`HostFile`]: a regular file the user selected, or that the
//!   [`SidecarResolver`] approved. Nothing else on the host is opened.
//! - [`SourceSlice`]: a checked `u64` window of another source, such as an
//!   archive after a program. A read never leaves the window.
//! - [`Spool`]: a private temporary copy of bytes that cannot be read in
//!   place, such as a compressed entry, held under the traversal's
//!   temporary-disk budget and removed when the last user drops it.
//!
//! Each source checks the whole chain it depends on in
//! [`ReadSource::check_unchanged`], so a change to the selected file
//! invalidates every layer opened from it with `SourceChanged`.
//!
//! Providers still read host files. A source reaches one as a
//! [`ProviderSource`]: a file and, for a provider that reads windows, the
//! window inside it; any other source is spooled first.

mod budget;
mod detect;
mod nested;
mod sidecar;
#[cfg(test)]
mod tests;

pub use budget::{BudgetUsage, Reservation, TraversalBudget, TraversalLimits};
pub use detect::{Confidence, Detection, Interpretation, detect};
pub(in crate::archive) use nested::open_host;
pub use nested::{LayerEntry, OpenRequest, SourceLayerInfo, SourceLocation, open_nested};
pub use sidecar::{
    FileKey, ResolvedSidecar, SidecarKind, SidecarPolicy, SidecarReference, SidecarRequest,
    SidecarResolver, validate_sidecar_name,
};

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use same_file::Handle;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::provider::SourceStamp;
use super::{ArchiveError, EntryId};

/// The bytes a source reads at most at a time, between budget and
/// cancellation checks.
pub const READ_CHUNK: usize = 64 * 1024;

/// A bounded, read-only, positional view of bytes. Implementations are
/// owned and shareable (`Arc<dyn ReadSource>`), and a read never returns
/// bytes outside `0..len()`.
pub trait ReadSource: fmt::Debug + Send + Sync {
    /// The number of bytes the source holds.
    fn len(&self) -> u64;

    /// Whether the source holds no bytes.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Read at most `buffer.len()` bytes at `offset`, and return how many.
    /// Zero means `offset` is at or past the end; a shorter count is not
    /// an end. An offset past the end is not an error.
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError>;

    /// Where the bytes come from, outermost first.
    fn identity(&self) -> &SourceIdentity;

    /// Fail with `SourceChanged` when this source, or a source it was read
    /// from, is no longer the one that was opened.
    fn check_unchanged(&self) -> Result<(), ArchiveError>;

    /// The regular file holding these bytes and where in it they are, with
    /// a freshly opened handle of its own, for a provider that reads files.
    /// `None` for a source with no such file.
    fn host_window(&self) -> Option<Result<HostWindow, ArchiveError>> {
        None
    }
}

/// A part of a file: `len` bytes from `start`. The fields are private, so
/// every window has an end that fits a `u64`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct SourceWindow {
    start: u64,
    len: u64,
    #[serde(skip)]
    end: u64,
}

impl SourceWindow {
    /// A window, refused when its end does not fit a `u64`.
    pub fn new(start: u64, len: u64) -> Result<Self, ArchiveError> {
        let end = start
            .checked_add(len)
            .ok_or_else(|| ArchiveError::InvalidArchive("source window end overflows".into()))?;
        Ok(Self { start, len, end })
    }

    /// The whole of a source of `len` bytes.
    pub fn whole(len: u64) -> Self {
        Self {
            start: 0,
            len,
            end: len,
        }
    }

    pub fn start(self) -> u64 {
        self.start
    }

    pub fn len(self) -> u64 {
        self.len
    }

    pub fn is_empty(self) -> bool {
        self.len == 0
    }

    /// The offset after the last byte.
    pub fn end(self) -> u64 {
        self.end
    }

    /// The part `offset..offset + len` of this window, refused when it
    /// does not lie inside it.
    pub fn narrow(self, offset: u64, len: u64) -> Result<Self, ArchiveError> {
        let end = offset
            .checked_add(len)
            .ok_or_else(|| ArchiveError::InvalidArchive("source slice end overflows".into()))?;
        if end > self.len {
            return Err(ArchiveError::InvalidArchive(format!(
                "source slice {offset}..{end} lies outside its {}-byte source",
                self.len
            )));
        }
        Self::new(
            self.start.checked_add(offset).ok_or_else(|| {
                ArchiveError::InvalidArchive("source slice start overflows".into())
            })?,
            len,
        )
    }
}

/// A regular file with an independent handle, verified to be the file a
/// source was opened from, and the window of it the source covers.
#[derive(Debug)]
pub struct HostWindow {
    pub path: PathBuf,
    pub file: File,
    pub window: SourceWindow,
}

/// Where a source's bytes come from, outermost first.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SourceIdentity {
    pub layers: Vec<SourceLayer>,
}

/// One step from the selected file to a source.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceLayer {
    /// A regular file the user selected or the resolver approved.
    File {
        /// For display only; `native` is the path that was opened.
        path: String,
        length: u64,
        #[serde(skip)]
        native: PathBuf,
    },
    /// Bytes `offset..offset + length` of the layer before.
    Slice { offset: u64, length: u64 },
    /// One entry of the archive the layers before hold.
    Entry {
        snapshot: String,
        metadata_revision: String,
        entry_id: EntryId,
        name: String,
        provider: String,
        format: String,
    },
    /// A private copy of the layer before.
    Spool { length: u64 },
}

impl SourceIdentity {
    fn file(path: &Path, length: u64) -> Self {
        Self {
            layers: vec![SourceLayer::File {
                path: path.to_string_lossy().into_owned(),
                length,
                native: path.to_owned(),
            }],
        }
    }

    /// This identity with `layer` after it.
    pub fn with(&self, layer: SourceLayer) -> Self {
        let mut layers = self.layers.clone();
        layers.push(layer);
        Self { layers }
    }

    /// The native path of the outermost file.
    pub fn root_path(&self) -> Option<&Path> {
        match self.layers.first() {
            Some(SourceLayer::File { native, .. }) => Some(native),
            _ => None,
        }
    }

    /// A reproducible SHA-256 over every layer, including native paths,
    /// for keys of caches derived from this source.
    pub fn fingerprint(&self) -> String {
        let mut hash = Sha256::new();
        hash.update(b"arcforge-source-identity-v1\0");
        for layer in &self.layers {
            match layer {
                SourceLayer::File { native, length, .. } => {
                    hash.update(b"file\0");
                    hash.update(native.as_os_str().as_encoded_bytes());
                    hash.update(b"\0");
                    hash.update(length.to_le_bytes());
                }
                SourceLayer::Slice { offset, length } => {
                    hash.update(b"slice\0");
                    hash.update(offset.to_le_bytes());
                    hash.update(length.to_le_bytes());
                }
                SourceLayer::Entry {
                    snapshot,
                    metadata_revision,
                    entry_id,
                    provider,
                    format,
                    ..
                } => {
                    hash.update(b"entry\0");
                    for part in [snapshot, metadata_revision, provider, format] {
                        hash.update(part.as_bytes());
                        hash.update(b"\0");
                    }
                    hash.update(entry_id.to_le_bytes());
                }
                SourceLayer::Spool { length } => {
                    hash.update(b"spool\0");
                    hash.update(length.to_le_bytes());
                }
            }
        }
        hex(&hash.finalize())
    }
}

/// A regular file the user selected or the sidecar resolver approved.
/// Construction never searches the host: the path is opened as given.
pub struct HostFile {
    path: PathBuf,
    file: File,
    handle: Handle,
    stamp: SourceStamp,
    length: u64,
    identity: SourceIdentity,
    _slot: Option<sidecar::HandleSlot>,
}

impl fmt::Debug for HostFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostFile")
            .field("path", &self.path)
            .field("length", &self.length)
            .finish_non_exhaustive()
    }
}

impl HostFile {
    /// Open the regular file the user selected. A relative path is taken
    /// from the current folder; a link is followed, as the user's choice.
    pub fn open_selected(path: &Path) -> Result<Self, ArchiveError> {
        let path = absolute(path)?;
        let file = File::open(&path)?;
        Self::from_open(path, file, None)
    }

    pub(in crate::archive) fn from_open(
        path: PathBuf,
        file: File,
        slot: Option<sidecar::HandleSlot>,
    ) -> Result<Self, ArchiveError> {
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(ArchiveError::Unsupported(
                "source is not a regular file".into(),
            ));
        }
        let length = metadata.len();
        let stamp = SourceStamp::from_metadata(metadata)?;
        let handle = Handle::from_file(file.try_clone()?)?;
        Ok(Self {
            identity: SourceIdentity::file(&path, length),
            path,
            file,
            handle,
            stamp,
            length,
            _slot: slot,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Open the path again and check that it names the same, unchanged
    /// file; the new handle has a cursor of its own.
    fn reopen(&self) -> Result<File, ArchiveError> {
        let file = File::open(&self.path).map_err(|_| ArchiveError::SourceChanged)?;
        if Handle::from_file(file.try_clone()?)? != self.handle
            || SourceStamp::from_metadata(file.metadata()?)? != self.stamp
        {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(file)
    }
}

impl ReadSource for HostFile {
    fn len(&self) -> u64 {
        self.length
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        read_file_at(&self.file, self.length, offset, buffer)
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        let current = SourceStamp::from_metadata(self.file.metadata()?)
            .map_err(|_| ArchiveError::SourceChanged)?;
        if current != self.stamp {
            return Err(ArchiveError::SourceChanged);
        }
        let named = Handle::from_path(&self.path).map_err(|_| ArchiveError::SourceChanged)?;
        let named_stamp = std::fs::metadata(&self.path)
            .ok()
            .and_then(|metadata| SourceStamp::from_metadata(metadata).ok());
        if named != self.handle || named_stamp.as_ref() != Some(&self.stamp) {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(())
    }

    fn host_window(&self) -> Option<Result<HostWindow, ArchiveError>> {
        Some(self.reopen().map(|file| HostWindow {
            path: self.path.clone(),
            file,
            window: SourceWindow::whole(self.length),
        }))
    }
}

/// Bytes `offset..offset + len` of another source. Bounds are checked
/// when the slice is made and on every read, before any I/O.
#[derive(Debug)]
pub struct SourceSlice {
    parent: Arc<dyn ReadSource>,
    offset: u64,
    length: u64,
    identity: SourceIdentity,
}

impl SourceSlice {
    /// The slice, refused when its end overflows or lies past the parent.
    pub fn new(
        parent: Arc<dyn ReadSource>,
        offset: u64,
        length: u64,
    ) -> Result<Self, ArchiveError> {
        SourceWindow::whole(parent.len()).narrow(offset, length)?;
        let identity = parent
            .identity()
            .with(SourceLayer::Slice { offset, length });
        Ok(Self {
            parent,
            offset,
            length,
            identity,
        })
    }

    pub fn offset(&self) -> u64 {
        self.offset
    }
}

impl ReadSource for SourceSlice {
    fn len(&self) -> u64 {
        self.length
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let Some(available) = self.length.checked_sub(offset).filter(|left| *left > 0) else {
            return Ok(0);
        };
        let count = usize::try_from(available).map_or(buffer.len(), |left| left.min(buffer.len()));
        let at = self
            .offset
            .checked_add(offset)
            .ok_or_else(|| ArchiveError::InvalidArchive("source slice offset overflows".into()))?;
        let read = self.parent.read_at(at, &mut buffer[..count])?;
        // A parent that returned more than asked for would break the window.
        if read > count {
            return Err(ArchiveError::InvalidArchive(
                "a source returned more bytes than requested".into(),
            ));
        }
        Ok(read)
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.parent.check_unchanged()
    }

    fn host_window(&self) -> Option<Result<HostWindow, ArchiveError>> {
        Some(self.parent.host_window()?.and_then(|mut host| {
            host.window = host.window.narrow(self.offset, self.length)?;
            Ok(host)
        }))
    }
}

/// A private copy of bytes that cannot be read in place, in a folder only
/// this user can open. It holds its size of the traversal's temporary-disk
/// budget and is removed when dropped.
pub struct Spool {
    directory: PathBuf,
    path: PathBuf,
    file: File,
    handle: Handle,
    stamp: SourceStamp,
    length: u64,
    identity: SourceIdentity,
    backing: Option<Arc<dyn ReadSource>>,
    _held: Reservation,
}

impl fmt::Debug for Spool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Spool")
            .field("path", &self.path)
            .field("length", &self.length)
            .finish_non_exhaustive()
    }
}

/// Writes a [`Spool`], charging each byte to the traversal: refused before
/// the first write when a declared length does not fit, and stopped as soon
/// as the bytes written pass the limit, the declared length, the budget, the
/// deadline or a cancellation.
pub struct SpoolWriter {
    budget: TraversalBudget,
    directory: PathBuf,
    path: PathBuf,
    file: Option<File>,
    written: u64,
    expected: Option<u64>,
    limit: u64,
    held: Reservation,
}

impl fmt::Debug for SpoolWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpoolWriter")
            .field("path", &self.path)
            .field("written", &self.written)
            .finish_non_exhaustive()
    }
}

impl SpoolWriter {
    /// A new spool named after `name`, so detection by name sees the
    /// entry's own name. `expected` is the length the source declares, if
    /// it does; `limit` the most this spool may hold.
    pub fn create(
        budget: &TraversalBudget,
        name: &str,
        expected: Option<u64>,
        limit: u64,
    ) -> Result<Self, ArchiveError> {
        budget.check()?;
        if let Some(expected) = expected
            && expected > limit
        {
            return Err(ArchiveError::LimitExceeded(format!(
                "a private copy of {expected} bytes is larger than the {limit}-byte spool limit"
            )));
        }
        let held = budget.reserve_temp(expected.unwrap_or(0))?;
        let directory = private_directory()?;
        let path = directory.join(spool_name(name));
        let file = match create_private_file(&path) {
            Ok(file) => file,
            Err(error) => {
                let _ = std::fs::remove_dir(&directory);
                return Err(error.into());
            }
        };
        Ok(Self {
            budget: budget.clone(),
            directory,
            path,
            file: Some(file),
            written: 0,
            expected,
            limit,
            held,
        })
    }

    pub fn written(&self) -> u64 {
        self.written
    }

    /// Give the private copy `mark`, the enclosing file's "downloaded from
    /// the internet" mark, so what is extracted from it carries the mark
    /// too. `false` when the temporary folder cannot store it.
    pub(in crate::archive) fn mark(
        &self,
        mark: &super::DownloadMark,
    ) -> Result<bool, ArchiveError> {
        let file = self
            .file
            .as_ref()
            .ok_or_else(|| ArchiveError::Io("the spool is finished".into()))?;
        let file = cap_std::fs::File::from_std(file.try_clone()?);
        let name = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(mark.set_on_file(&file, &self.directory, &name)?)
    }

    /// The finished spool. `backing` is checked whenever the spool is,
    /// so a change to the source it was copied from invalidates it.
    pub fn finish(
        mut self,
        identity: SourceIdentity,
        backing: Option<Arc<dyn ReadSource>>,
    ) -> Result<Spool, ArchiveError> {
        self.budget.check()?;
        if let Some(expected) = self.expected
            && expected != self.written
        {
            return Err(ArchiveError::InvalidArchive(format!(
                "the copy holds {} bytes; {expected} were declared",
                self.written
            )));
        }
        let mut file = self.file.take().expect("an unfinished spool has its file");
        file.flush()?;
        let metadata = file.metadata()?;
        if metadata.len() != self.written {
            return Err(ArchiveError::SourceChanged);
        }
        let stamp = SourceStamp::from_metadata(metadata)?;
        let handle = Handle::from_file(file.try_clone()?)?;
        let held = std::mem::replace(&mut self.held, self.budget.reserve_temp(0)?);
        let directory = std::mem::take(&mut self.directory);
        let path = std::mem::take(&mut self.path);
        Ok(Spool {
            identity: identity.with(SourceLayer::Spool {
                length: self.written,
            }),
            directory,
            path,
            file,
            handle,
            stamp,
            length: self.written,
            backing,
            _held: held,
        })
    }
}

impl Write for SpoolWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let fail = |error: ArchiveError| io::Error::other(error);
        self.budget.check().map_err(fail)?;
        let count = buffer.len() as u64;
        let total = self
            .written
            .checked_add(count)
            .ok_or_else(|| fail(ArchiveError::LimitExceeded("spool length".into())))?;
        if total > self.limit {
            return Err(fail(ArchiveError::LimitExceeded(format!(
                "the private copy passed its {}-byte spool limit",
                self.limit
            ))));
        }
        if self.expected.is_some_and(|expected| total > expected) {
            return Err(fail(ArchiveError::InvalidArchive(
                "the entry is longer than its recorded size".into(),
            )));
        }
        if let Some(more) = total.checked_sub(self.held.bytes()) {
            self.held.grow(more).map_err(fail)?;
        }
        self.budget.charge_decoded(count).map_err(fail)?;
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("the spool is finished"))?
            .write_all(buffer)?;
        self.written = total;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.file.as_mut() {
            Some(file) => file.flush(),
            None => Ok(()),
        }
    }
}

impl Drop for SpoolWriter {
    fn drop(&mut self) {
        if self.file.take().is_some() {
            remove_private(&self.path, &self.directory);
        }
    }
}

impl Spool {
    /// The private file's native path; it exists while the spool does.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl ReadSource for Spool {
    fn len(&self) -> u64 {
        self.length
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        read_file_at(&self.file, self.length, offset, buffer)
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        let current = SourceStamp::from_metadata(self.file.metadata()?)
            .map_err(|_| ArchiveError::SourceChanged)?;
        let named = Handle::from_path(&self.path).map_err(|_| ArchiveError::SourceChanged)?;
        if current != self.stamp || named != self.handle {
            return Err(ArchiveError::SourceChanged);
        }
        match &self.backing {
            Some(backing) => backing.check_unchanged(),
            None => Ok(()),
        }
    }

    fn host_window(&self) -> Option<Result<HostWindow, ArchiveError>> {
        let reopen = || -> Result<HostWindow, ArchiveError> {
            let file = File::open(&self.path).map_err(|_| ArchiveError::SourceChanged)?;
            if Handle::from_file(file.try_clone()?)? != self.handle
                || SourceStamp::from_metadata(file.metadata()?)? != self.stamp
            {
                return Err(ArchiveError::SourceChanged);
            }
            Ok(HostWindow {
                path: self.path.clone(),
                file,
                window: SourceWindow::whole(self.length),
            })
        };
        Some(reopen())
    }
}

impl Drop for Spool {
    fn drop(&mut self) {
        remove_private(&self.path, &self.directory);
    }
}

/// `Read` and `Seek` over a source, charging every byte read to the
/// traversal and checking it between bounded reads. A seek outside the
/// source is refused.
#[derive(Debug)]
pub struct SourceCursor {
    source: Arc<dyn ReadSource>,
    budget: TraversalBudget,
    position: u64,
}

impl SourceCursor {
    pub fn new(source: Arc<dyn ReadSource>, budget: &TraversalBudget) -> Self {
        Self {
            source,
            budget: budget.clone(),
            position: 0,
        }
    }
}

impl Read for SourceCursor {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.budget.check().map_err(io::Error::other)?;
        let count = buffer.len().min(READ_CHUNK);
        let read = self
            .source
            .read_at(self.position, &mut buffer[..count])
            .map_err(io::Error::other)?;
        self.budget
            .charge_read(read as u64)
            .map_err(io::Error::other)?;
        self.position = self
            .position
            .checked_add(read as u64)
            .filter(|position| *position <= self.source.len())
            .ok_or_else(|| {
                io::Error::other(ArchiveError::InvalidArchive(
                    "a read passed the end of its source".into(),
                ))
            })?;
        Ok(read)
    }
}

impl Seek for SourceCursor {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        let length = self.source.len();
        let position = match target {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(delta) => length.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
        }
        .filter(|position| *position <= length)
        .ok_or_else(|| {
            io::Error::other(ArchiveError::InvalidArchive(
                "seek is outside the source".into(),
            ))
        })?;
        self.position = position;
        Ok(position)
    }
}

/// Counts the bytes a provider reads while it opens a window of a file,
/// so the traversal can charge them. A provider that opens whole files is
/// charged what its session reports reading, or everything it was allowed
/// when it does not say.
#[derive(Clone, Debug, Default)]
pub struct ReadMeter(Arc<AtomicU64>);

impl ReadMeter {
    pub fn add(&self, bytes: u64) {
        self.0.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn total(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// Read up to `buffer.len()` bytes of `file` at `offset`, never past
/// `length`, the length the source was opened with.
fn read_file_at(
    file: &File,
    length: u64,
    offset: u64,
    buffer: &mut [u8],
) -> Result<usize, ArchiveError> {
    let Some(available) = length.checked_sub(offset).filter(|left| *left > 0) else {
        return Ok(0);
    };
    let count = usize::try_from(available).map_or(buffer.len(), |left| left.min(buffer.len()));
    let buffer = &mut buffer[..count];
    #[cfg(unix)]
    let read = std::os::unix::fs::FileExt::read_at(file, buffer, offset)?;
    #[cfg(windows)]
    let read = std::os::windows::fs::FileExt::seek_read(file, buffer, offset)?;
    #[cfg(not(any(unix, windows)))]
    let read = {
        let mut file = file;
        file.seek(SeekFrom::Start(offset))?;
        file.read(buffer)?
    };
    Ok(read)
}

fn absolute(path: &Path) -> Result<PathBuf, ArchiveError> {
    if path.is_absolute() {
        return Ok(path.to_owned());
    }
    #[cfg(windows)]
    {
        Ok(std::path::absolute(path)?)
    }
    #[cfg(not(windows))]
    {
        Ok(std::env::current_dir()?.join(path))
    }
}

/// A new folder under the system temporary folder that only this user can
/// open, with a random name.
fn private_directory() -> Result<PathBuf, ArchiveError> {
    let base = std::env::temp_dir();
    for _ in 0..8 {
        let mut random = [0u8; 12];
        getrandom::fill(&mut random)
            .map_err(|error| ArchiveError::Io(format!("random spool name: {error}")))?;
        let directory = base.join(format!("arcforge-spool-{}", hex(&random)));
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = std::fs::DirBuilder::new();
            builder.mode(0o700);
            builder
        };
        // The per-user temporary folder, whose permissions new folders
        // inherit.
        #[cfg(not(unix))]
        let builder = std::fs::DirBuilder::new();
        match builder.create(&directory) {
            Ok(()) => return Ok(directory),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(ArchiveError::Io(
        "could not create a private spool folder".into(),
    ))
}

fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn remove_private(path: &Path, directory: &Path) {
    if !path.as_os_str().is_empty() {
        let _ = std::fs::remove_file(path);
    }
    if !directory.as_os_str().is_empty() {
        let _ = std::fs::remove_dir(directory);
    }
}

/// A portable file name for a spool, from an entry's name: its last
/// component, with characters no platform accepts replaced, at most 120
/// bytes, and never empty, `.` or `..`.
fn spool_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut cleaned = String::new();
    for character in base.chars() {
        let replaced = if character.is_control()
            || matches!(character, '<' | '>' | ':' | '"' | '|' | '?' | '*')
        {
            '_'
        } else {
            character
        };
        if cleaned.len() + replaced.len_utf8() > 120 {
            break;
        }
        cleaned.push(replaced);
    }
    let cleaned = cleaned.trim_end_matches(['.', ' ']).to_owned();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "entry".into()
    } else if sidecar::reserved_device_name(&cleaned) {
        format!("_{cleaned}")
    } else {
        cleaned
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
    }
    text
}
