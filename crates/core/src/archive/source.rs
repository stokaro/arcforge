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
//!   temporary-disk budget and removed when the last user drops it. It
//!   lives in a private folder of the process session (#39), so a copy a
//!   crash leaves behind is found by the startup scan.
//!
//! Each source checks the whole chain it depends on in
//! [`ReadSource::check_unchanged`], so a change to the selected file
//! invalidates every layer opened from it with `SourceChanged`.
//!
//! Providers still read host files. A source reaches one as a
//! [`ProviderSource`]: a file and, for a provider that reads windows, the
//! window inside it. A split ZIP's files reach the ZIP provider as the set
//! itself, read where they are ([`InPlaceSet`]). A virtual disk supplies
//! checked random reads to compatible providers. Others can require a spool.

#[cfg(not(arcforge_variant = "unpacker-free"))]
mod beside;
mod budget;
mod cut;
mod detect;
mod file;
mod host_stream;
pub(in crate::archive) mod layout;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod named;
mod nested;
mod parts;
mod sidecar;
#[cfg(test)]
pub(in crate::archive) use sidecar::LISTINGS;
pub(in crate::archive) mod split;
pub(in crate::archive) mod split_zip;
mod state;
#[cfg(test)]
mod tests;

#[cfg(not(arcforge_variant = "unpacker-free"))]
pub(in crate::archive) use beside::{Beside, Neighbor, SetSource, name_of};
pub(in crate::archive) use budget::MetadataCharge;
pub use budget::{BudgetUsage, Reservation, TraversalBudget, TraversalLimits};
#[cfg(not(arcforge_variant = "unpacker-free"))]
pub(in crate::archive) use detect::PROBE_BYTES;
pub(in crate::archive) use detect::Route;
pub(in crate::archive) use detect::detect_with_progress;
pub(in crate::archive) use detect::group_digits;
pub use detect::{Confidence, Detection, Interpretation, detect};
pub(in crate::archive) use file::{SourceFile, read_at};
pub use host_stream::{HostReader, HostStamp, HostStream};
#[cfg(not(arcforge_variant = "unpacker-free"))]
pub(in crate::archive) use named::{Named, named_file};
pub use nested::{
    LayerEntry, NestedOpenFailure, OpenRequest, SPLIT_CHOICE, SPLIT_PREFIX, Siblings,
    SourceLayerInfo, SourceLocation, detect_entry, open_nested, open_nested_diagnosed,
};
#[cfg(test)]
pub(in crate::archive) use nested::{OpenHookGuard, on_open_for_tests};
pub(in crate::archive) use nested::{check_level, open_detected, open_host};
pub use parts::{
    JoinedSource, MAX_OPEN_PARTS, PartFile, PartReader, PartSource, Parts, SidecarAccess,
};
pub(in crate::archive) use sidecar::HandleSlot as HeldHandle;
pub use sidecar::{
    FileKey, ResolvedSidecar, SidecarFound, SidecarKind, SidecarPolicy, SidecarReference,
    SidecarRequest, SidecarResolver, SidecarSeal, validate_sidecar_name,
};
pub use split::SplitName;
pub(in crate::archive) use split::{missing_part, os_string_from_bytes};
pub use state::FileState;

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError};

use same_file::Handle;
use serde::Serialize;

use super::stamp::{Evidence, KeptStamp, SourceStamp};
use super::temporary::{PrivateFolder, Sensitivity};
use super::{ArchiveError, EntryId, OpenPhase, OpenProgress, OpenProgressSink};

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

    /// Account for backing bytes even if a sector check fails after the
    /// read. A direct source only needs to count successful reads.
    fn read_counted(
        &self,
        offset: u64,
        buffer: &mut [u8],
        charged: &mut u64,
    ) -> Result<usize, ArchiveError> {
        let n = self.read_at(offset, buffer)?;
        *charged = charged.saturating_add(self.stored_bytes(offset, n as u64));
        Ok(n)
    }

    /// Sector size when an enclosing volume declares it. Plain byte
    /// sources leave the choice to the partition reader.
    fn logical_sector(&self) -> Option<u64> {
        None
    }

    /// The disc sector where these bytes start, for a data track of a CD
    /// image. A file system on a track that does not start the disc
    /// addresses sectors from the start of the disc.
    fn disc_sector(&self) -> Option<u64> {
        None
    }

    /// Data tracks in disc order, only for a complete track of an
    /// optical image. Offsets into this source still refer to it alone.
    fn disc_tracks(&self) -> Vec<Arc<dyn ReadSource>> {
        Vec::new()
    }

    /// Backing bytes read for an in-bounds logical range. Sparse
    /// sources exclude holes. The output and metadata limits still
    /// apply to all bytes returned to the caller.
    fn stored_bytes(&self, _offset: u64, length: u64) -> u64 {
        length
    }

    /// Where the bytes come from, outermost first.
    fn identity(&self) -> &SourceIdentity;

    /// Fail with `SourceChanged` when this source, or a source it was read
    /// from, is no longer the one that was opened.
    fn check_unchanged(&self) -> Result<(), ArchiveError>;

    /// [`Self::check_unchanged`] for the files that hold `length` bytes from
    /// `offset`, between the entries of one pass: a set of many files is not
    /// checked whole for each entry. The pass checks all of them where it
    /// starts and where it ends.
    fn check_unchanged_in(&self, _offset: u64, _length: u64) -> Result<(), ArchiveError> {
        self.check_unchanged()
    }

    /// Check only a private, already materialized copy. Saving it as a new
    /// file can recover edits even when its enclosing file was replaced.
    fn check_private_copy(&self) -> Result<(), ArchiveError> {
        Err(ArchiveError::Unsupported(
            "This archive has no private copy to save.".into(),
        ))
    }

    /// The enclosing file's download mark, without a host window that
    /// would give a reader unrelated bytes from the physical container.
    fn image_origin(&self) -> Option<&Arc<ImageOrigin>> {
        None
    }

    /// The regular file holding these bytes and where in it they are, with
    /// a freshly opened handle of its own, for a provider that reads files.
    /// `None` for a source with no such file.
    fn host_window(&self) -> Option<Result<HostWindow, ArchiveError>> {
        None
    }

    /// How many files of a split these bytes are joined from; 1 for any
    /// other source.
    fn joined_parts(&self) -> usize {
        1
    }

    /// The latest modification time of the files of a split these bytes
    /// are joined from, which their private copy takes; `None` for any
    /// other source.
    fn joined_modified(&self) -> Option<std::time::SystemTime> {
        None
    }

    /// Every file of the set these bytes come from, in order: the parts of a
    /// byte split or the volumes of a split ZIP. Empty for one file.
    fn set_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    /// For a set of files a provider reads where they are, such as a
    /// split ZIP's (#491): what it needs to know of them besides their
    /// bytes. `None` for any other source.
    fn in_place_set(&self) -> Option<&InPlaceSet> {
        None
    }

    /// Whether a native preview host lends these bytes for one request
    /// (#94): a provider reads them in place or not at all, since a
    /// private copy of a stream the host owns is not made implicitly.
    fn lent(&self) -> bool {
        false
    }
}

/// What a provider reading a set of files where they are needs to know of
/// the set besides its bytes.
#[derive(Debug)]
pub struct InPlaceSet {
    /// How many files the set has.
    pub volumes: usize,
    /// Their lengths added up.
    pub total: u64,
    /// Rows for Info: the files with their sizes, and which one was opened.
    pub details: Vec<super::FormatDetail>,
    /// The file the user selected, one of the set's.
    pub(in crate::archive) selected: Arc<PartFile>,
}

impl InPlaceSet {
    /// A handle of its own to the file the user selected, checked to be the
    /// file that was opened.
    pub(in crate::archive) fn selected_file(&self) -> Result<HostWindow, ArchiveError> {
        self.selected.host_window()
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
    /// Relative to this window only, when detection selected a specific
    /// directory. A narrower view does not inherit the parent's record.
    #[serde(skip)]
    pub(in crate::archive) end_record: Option<u64>,
    /// Where detection found the first entry of a ZIP whose offsets count from
    /// the start of this window, which has a script or a program in front.
    #[serde(skip)]
    pub(in crate::archive) first_entry: u64,
    /// What is before the first entry is only the mark of a split ZIP, on
    /// one that has one volume. A save does without it.
    #[serde(skip)]
    pub(in crate::archive) split_mark: bool,
}

impl SourceWindow {
    /// A window, refused when its end does not fit a `u64`.
    pub fn new(start: u64, len: u64) -> Result<Self, ArchiveError> {
        let end = start
            .checked_add(len)
            .ok_or_else(|| ArchiveError::InvalidArchive("source window end overflows".into()))?;
        Ok(Self {
            start,
            len,
            end,
            end_record: None,
            first_entry: 0,
            split_mark: false,
        })
    }

    /// The whole of a source of `len` bytes.
    pub fn whole(len: u64) -> Self {
        Self {
            start: 0,
            len,
            end: len,
            end_record: None,
            first_entry: 0,
            split_mark: false,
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

    /// The bytes before the first entry of a ZIP that a save would lose.
    pub(in crate::archive) fn data_before(self) -> u64 {
        if self.split_mark { 0 } else { self.first_entry }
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
    /// The place `file` takes in the traversal's count of open handles,
    /// when it was reopened from a resolved file beside the archive. Keep
    /// it for as long as `file` stays open.
    pub(in crate::archive) slot: Option<sidecar::HandleSlot>,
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
    /// A logical sector map over the previous layer.
    LogicalDisk { length: u64 },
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
    /// A private copy of the layer before, with the CRC-32 of its bytes,
    /// which tells a copy that repeats an enclosing one.
    Spool { length: u64, crc32: u32 },
    /// A stream a native preview host lent for one request, which has no
    /// path ArcForge could open again. `name` is the host's, for display.
    Host { name: String, length: u64 },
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

    /// Whether a private copy of `length` bytes with this CRC-32 repeats
    /// one of the copies in this chain: an entry that holds the archive it
    /// is inside, which could be opened inside itself without end.
    pub fn repeats_copy(&self, length: u64, crc32: u32) -> bool {
        self.layers.iter().any(|layer| {
            matches!(layer, SourceLayer::Spool { length: copy, crc32: sum } if *copy == length && *sum == crc32)
        })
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
}

/// A regular file the user selected or the sidecar resolver approved.
/// Construction never searches the host: the path is opened as given.
pub struct HostFile {
    path: PathBuf,
    file: File,
    handle: Handle,
    stamp: KeptStamp,
    length: u64,
    identity: SourceIdentity,
    slot: Option<sidecar::HandleSlot>,
    /// Whether opening the path again may follow a link at its end: the
    /// user selected or chose the path, link or not. A file the resolver
    /// found beside an archive was not a link, so one there now is not it.
    follow: bool,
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
    /// from the current folder; a link is followed, as the user's choice. A
    /// FIFO or a device is refused without waiting on it.
    pub fn open_selected(path: &Path) -> Result<Self, ArchiveError> {
        let path = absolute(path)?;
        let file = open_for_reading(&path, true)?;
        Self::from_open(path, file, None, true)
    }

    /// The source for `file`, opened from `path`; `follow` says whether
    /// opening the path again may follow a link at its end.
    pub(in crate::archive) fn from_open(
        path: PathBuf,
        file: File,
        slot: Option<sidecar::HandleSlot>,
        follow: bool,
    ) -> Result<Self, ArchiveError> {
        let evidence = Evidence::of(&file, SourceStamp::of(&file)?);
        Self::with_evidence(path, file, slot, follow, evidence)
    }

    /// [`Self::from_open`] with the evidence just taken of `file`.
    fn with_evidence(
        path: PathBuf,
        file: File,
        slot: Option<sidecar::HandleSlot>,
        follow: bool,
        evidence: Evidence,
    ) -> Result<Self, ArchiveError> {
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(ArchiveError::Unsupported(
                "source is not a regular file".into(),
            ));
        }
        let length = metadata.len();
        #[cfg(test)]
        nested::opened_host_file(&path);
        let handle = Handle::from_file(file.try_clone()?)?;
        Ok(Self {
            identity: SourceIdentity::file(&path, length),
            path,
            file,
            handle,
            stamp: KeptStamp::new(evidence),
            length,
            slot,
            follow,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Persistent filesystem identity of the open file for a recent archive.
    pub(crate) fn file_record_identity(&self) -> std::io::Result<String> {
        super::temporary::file_identity(&self.file)
    }

    pub(in crate::archive) fn matches_handle(&self, handle: &Handle) -> bool {
        &self.handle == handle
    }

    /// Stamp the file that a save published, or return a warning when it is
    /// another one by now. Linking the file under its name and removing the
    /// name in the private folder change its change time. On Windows so does
    /// closing the last handle that wrote it, and a name goes only with the
    /// last handle opened through it. So call this after
    /// [`super::provider::StagingZip::finish`], which does all of that.
    pub(in crate::archive) fn stamp_published(&self) -> Option<String> {
        self.refresh_published_stamp().err().map(|error| {
            format!("the new archive is published, but could not be reopened: {error}")
        })
    }

    fn refresh_published_stamp(&self) -> Result<(), ArchiveError> {
        let current = SourceStamp::of(&self.file)?;
        if self.file.metadata()?.len() != self.length
            || current.modified() != self.stamp.get().modified()
        {
            return Err(ArchiveError::SourceChanged);
        }
        let named = open_for_reading(&self.path, false)?;
        if Handle::from_file(named.try_clone()?)? != self.handle
            || !SourceStamp::of(&named)?.same_data(&current)
        {
            return Err(ArchiveError::SourceChanged);
        }
        self.stamp.refresh(current);
        Ok(())
    }

    /// Open the path again and check that it names the same, unchanged
    /// file; the new handle has a cursor of its own. A FIFO or a device put
    /// in its place is not waited on, and a link is not followed unless the
    /// user chose the path.
    fn reopen(&self) -> Result<File, ArchiveError> {
        let file = open_for_reading(&self.path, self.follow)
            .map_err(|error| look_failed(&self.path, self.follow, error))?;
        if !file.metadata()?.is_file()
            || Handle::from_file(file.try_clone()?)? != self.handle
            || !self.stamp.admits(&file, &SourceStamp::of(&file)?)
        {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(file)
    }
}

/// Open `path` for reading without waiting on a FIFO or a device and,
/// unless `follow`, without following a link at its end. A regular file
/// reads as usual; the caller refuses anything else.
pub(in crate::archive) fn open_for_reading(path: &Path, follow: bool) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        let mut flags = rustix::fs::OFlags::NONBLOCK;
        if !follow {
            flags |= rustix::fs::OFlags::NOFOLLOW;
        }
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, flags.bits() as i32);
    }
    // FILE_FLAG_OPEN_REPARSE_POINT opens a link itself, which is then not
    // the file it was.
    #[cfg(windows)]
    if !follow {
        std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, 0x0020_0000);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    if file.metadata()?.is_file() {
        sidecar::clear_nonblocking(&file)?;
    }
    Ok(file)
}

/// Open `path`, a file the user selected or one ArcForge opened before,
/// as [`open_for_reading`] does, and refuse anything but a regular file: a
/// FIFO, a device or a folder put at the path is not waited on or read.
pub(in crate::archive) fn open_regular(path: &Path) -> std::io::Result<File> {
    let file = open_for_reading(path, true)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "it is not a regular file",
        ));
    }
    Ok(file)
}

/// What it means that a file which was opened before cannot be opened at `path` again.
/// The archive changed when the path names no file now, and its folder is still there.
/// Otherwise a disk was taken out, a connection ended or access is denied. The archive
/// can be whole then, so `error` stays (#1141).
pub(in crate::archive) fn look_failed(
    path: &Path,
    follow: bool,
    error: impl Into<ArchiveError>,
) -> ArchiveError {
    let found = if follow {
        std::fs::metadata(path)
    } else {
        std::fs::symlink_metadata(path)
    };
    let changed = match found {
        Ok(metadata) => !metadata.is_file(),
        Err(missing) => missing.kind() == std::io::ErrorKind::NotFound && has_folder(path),
    };
    if changed {
        ArchiveError::SourceChanged
    } else {
        error.into()
    }
}

fn has_folder(path: &Path) -> bool {
    path.parent().is_some_and(|folder| {
        let here = Path::new(".");
        std::fs::metadata(if folder.as_os_str().is_empty() {
            here
        } else {
            folder
        })
        .is_ok_and(|metadata| metadata.is_dir())
    })
}

/// Whether the text of an I/O error says that this process, or the system, may
/// open no more files. The text, because [`ArchiveError::Io`] keeps nothing else.
pub(in crate::archive) fn too_many_open_files(reason: &str) -> bool {
    #[cfg(unix)]
    let codes = [
        rustix::io::Errno::MFILE.raw_os_error(),
        rustix::io::Errno::NFILE.raw_os_error(),
    ];
    // ERROR_TOO_MANY_OPEN_FILES
    #[cfg(windows)]
    let codes = [4];
    #[cfg(not(any(unix, windows)))]
    let codes: [i32; 0] = [];
    codes
        .iter()
        .any(|&code| reason.contains(&std::io::Error::from_raw_os_error(code).to_string()))
}

/// The identity of the file at `path`, opened without waiting on a FIFO
/// or a device put there.
pub(in crate::archive) fn identity_at(path: &Path) -> std::io::Result<Handle> {
    Handle::from_file(open_for_reading(path, true)?)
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
        let current = SourceStamp::of(&self.file)?;
        if !self.stamp.admits(&self.file, &current) {
            return Err(ArchiveError::SourceChanged);
        }
        // The path must still name the same, unchanged file.
        self.reopen().map(drop)
    }

    fn host_window(&self) -> Option<Result<HostWindow, ArchiveError>> {
        let window = || -> Result<HostWindow, ArchiveError> {
            // A second handle to a counted file is counted too.
            let slot = self
                .slot
                .as_ref()
                .map(sidecar::HandleSlot::another)
                .transpose()?;
            Ok(HostWindow {
                path: self.path.clone(),
                file: self.reopen()?,
                window: SourceWindow::whole(self.length),
                slot,
            })
        };
        Some(window())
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

    /// The slice as the part of its parent that `identity` names.
    pub(in crate::archive) fn with_identity(mut self, identity: SourceIdentity) -> Self {
        self.identity = identity.with(SourceLayer::Slice {
            offset: self.offset,
            length: self.length,
        });
        self
    }
}

/// Only provenance is inherited by a mapped disk and its partitions.
#[derive(Debug)]
pub struct ImageOrigin {
    pub(in crate::archive) path: PathBuf,
    pub(in crate::archive) file: File,
}
impl ImageOrigin {
    pub(in crate::archive) fn mark(&self) -> Result<Option<super::DownloadMark>, ArchiveError> {
        Ok(super::DownloadMark::read(&self.file, &self.path)?)
    }
}

impl ReadSource for SourceSlice {
    fn logical_sector(&self) -> Option<u64> {
        self.parent.logical_sector()
    }
    fn disc_sector(&self) -> Option<u64> {
        self.parent.disc_sector().filter(|_| self.offset == 0)
    }
    fn disc_tracks(&self) -> Vec<Arc<dyn ReadSource>> {
        if self.offset == 0 && self.length == self.parent.len() {
            self.parent.disc_tracks()
        } else {
            Vec::new()
        }
    }
    fn stored_bytes(&self, offset: u64, length: u64) -> u64 {
        self.parent
            .stored_bytes(self.offset.saturating_add(offset), length)
    }

    fn image_origin(&self) -> Option<&Arc<ImageOrigin>> {
        self.parent.image_origin()
    }

    fn len(&self) -> u64 {
        self.length
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        self.read_counted(offset, buffer, &mut 0)
    }

    fn read_counted(
        &self,
        offset: u64,
        buffer: &mut [u8],
        charged: &mut u64,
    ) -> Result<usize, ArchiveError> {
        let Some(available) = self.length.checked_sub(offset).filter(|left| *left > 0) else {
            return Ok(0);
        };
        let count = usize::try_from(available).map_or(buffer.len(), |left| left.min(buffer.len()));
        let at = self
            .offset
            .checked_add(offset)
            .ok_or_else(|| ArchiveError::InvalidArchive("source slice offset overflows".into()))?;
        let read = self
            .parent
            .read_counted(at, &mut buffer[..count], charged)?;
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

    fn set_files(&self) -> Vec<PathBuf> {
        self.parent.set_files()
    }

    fn host_window(&self) -> Option<Result<HostWindow, ArchiveError>> {
        Some(self.parent.host_window()?.and_then(|mut host| {
            host.window = host.window.narrow(self.offset, self.length)?;
            Ok(host)
        }))
    }
}

/// A private copy of bytes that cannot be read in place, in a private
/// folder of the process session that only this user can open. It holds
/// its size of the traversal's temporary-disk budget and is removed, with
/// its folder, when dropped.
pub struct Spool {
    path: PathBuf,
    file: File,
    handle: Handle,
    stamp: SourceStamp,
    length: u64,
    crc32: u32,
    identity: SourceIdentity,
    backing: Option<Arc<dyn ReadSource>>,
    _held: Reservation,
    /// Last, so the file's handles are closed before the folder is
    /// removed: Windows refuses to remove an open file.
    _folder: SharedFolder,
}

/// A copy's private folder, shared with the list of live copies so that a
/// process ending on a signal can remove the folder, and close its handle,
/// while the copy still exists. Dropping the folder removes it.
type SharedFolder = Arc<std::sync::Mutex<Option<PrivateFolder>>>;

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
    path: PathBuf,
    file: Option<File>,
    written: u64,
    expected: Option<u64>,
    limit: u64,
    held: Reservation,
    crc: crc32fast::Hasher,
    /// Bytes written since the free space of the spool's volume was last
    /// asked.
    unchecked: u64,
    progress: OpenProgressSink,
    /// The system temporary folder that holds the recovery root: the
    /// folder the user can free space in.
    temporary: PathBuf,
    /// The modification time the copy gets when it is finished.
    modified: Option<std::time::SystemTime>,
    /// `None` once the spool took it over; after `file`, see [`Spool`].
    folder: Option<SharedFolder>,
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
        let (folder, path, file) = live::create(|| {
            let folder = private_folder()?;
            let path = folder.path().join(spool_name(name));
            // Dropping the folder on a failure removes it.
            let file = create_private_file(&path)?;
            Ok((folder, path, file))
        })?;
        let temporary = {
            let guard = folder.lock().unwrap_or_else(PoisonError::into_inner);
            let root = guard.as_ref().map(|folder| folder.session().root());
            root.and_then(Path::parent)
                .or(root)
                .unwrap_or(&path)
                .to_owned()
        };
        let writer = Self {
            budget: budget.clone(),
            path,
            file: Some(file),
            written: 0,
            expected,
            limit,
            held,
            crc: crc32fast::Hasher::new(),
            unchecked: 0,
            progress: OpenProgressSink::default(),
            temporary,
            modified: None,
            folder: Some(folder),
        };
        // A copy the recorded size already shows would not fit is refused
        // before anything is written; dropping the writer removes it.
        if let Some(expected) = expected {
            writer.check_space(Some(expected))?;
        }
        Ok(writer)
    }

    /// Refuse when the spool's volume would keep less than its reserve
    /// free, as extraction does: 256 MiB, or a twentieth of a volume under
    /// 5 GiB. `needed` is what is still to be written, when known.
    fn check_space(&self, needed: Option<u64>) -> Result<(), ArchiveError> {
        let Some(file) = self.file.as_ref() else {
            return Ok(());
        };
        let Some(space) = super::free_space::volume_space(file) else {
            return Ok(());
        };
        let short = match needed {
            Some(needed) => needed.saturating_add(space.reserve) > space.available,
            None => space.available < space.reserve,
        };
        if short {
            return Err(ArchiveError::SpoolSpace {
                folder: self.temporary.to_string_lossy().into_owned(),
                available: space.available,
                needed,
                reserve: space.reserve,
            });
        }
        Ok(())
    }

    pub fn written(&self) -> u64 {
        self.written
    }

    /// Report how far the copy has come to `progress`, as
    /// [`OpenPhase::Copying`] of the declared length, when there is one.
    pub fn with_progress(mut self, progress: &OpenProgressSink) -> Self {
        self.progress = progress.clone();
        self
    }

    /// Give the finished copy `modified` as its modification time, so an
    /// archive whose revision includes its file's time keeps the revision
    /// while what was copied stays the same.
    pub(in crate::archive) fn with_modified(
        mut self,
        modified: Option<std::time::SystemTime>,
    ) -> Self {
        self.modified = modified;
        self
    }

    #[cfg(test)]
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    #[cfg(test)]
    pub(super) fn folder(&self) -> std::sync::MutexGuard<'_, Option<PrivateFolder>> {
        self.folder
            .as_ref()
            .expect("the writer holds its folder")
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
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
        let folder = self
            .path
            .parent()
            .ok_or_else(|| ArchiveError::Io("the spool has no folder".into()))?;
        Ok(mark.set_on_file(&file, folder, Some(&name))?)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn make_read_only(&self) -> io::Result<()> {
        let file = self
            .file
            .as_ref()
            .expect("spool is still open for preparation");
        let mut permissions = file.metadata()?.permissions();
        permissions.set_readonly(true);
        file.set_permissions(permissions)
    }

    /// The finished spool. `backing` is checked whenever the spool is,
    /// so a change to the source it was copied from invalidates it. Until
    /// it succeeds the writer still owns the file, so any failure here
    /// removes it.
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
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| ArchiveError::Io("the spool is finished".into()))?;
        file.flush()?;
        if file.metadata()?.len() != self.written {
            return Err(ArchiveError::SourceChanged);
        }
        if let Some(modified) = self.modified {
            file.set_modified(modified)?;
        }
        let stamp = SourceStamp::of(file)?;
        let handle = Handle::from_file(file.try_clone()?)?;
        let held = std::mem::replace(&mut self.held, self.budget.reserve_temp(0)?);
        let crc32 = std::mem::take(&mut self.crc).finalize();
        // Nothing fails after this: the spool takes over the file.
        let file = self.file.take().expect("checked above");
        let folder = self.folder.take().expect("the writer holds its folder");
        let path = std::mem::take(&mut self.path);
        Ok(Spool {
            identity: identity.with(SourceLayer::Spool {
                length: self.written,
                crc32,
            }),
            path,
            file,
            handle,
            stamp,
            length: self.written,
            crc32,
            backing,
            _held: held,
            _folder: folder,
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
        if self.unchecked >= super::free_space::CHECK_INTERVAL || self.written == 0 {
            self.unchecked = 0;
            self.check_space(None).map_err(fail)?;
        }
        self.budget.charge_decoded(count).map_err(fail)?;
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("the spool is finished"))?
            .write_all(buffer)?;
        self.crc.update(buffer);
        self.written = total;
        self.unchecked = self.unchecked.saturating_add(count);
        self.progress.report(OpenProgress::bytes(
            OpenPhase::Copying,
            total,
            self.expected,
        ));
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
        // The folder, dropped after this, removes the copy with itself.
        if self.file.take().is_some() {
            live::forget(&self.path);
        }
    }
}

impl Spool {
    /// The private file's native path; it exists while the spool does.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The CRC-32 of the copy's bytes.
    pub fn crc32(&self) -> u32 {
        self.crc32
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

    fn check_private_copy(&self) -> Result<(), ArchiveError> {
        let current = SourceStamp::of(&self.file)?;
        let named =
            identity_at(&self.path).map_err(|error| look_failed(&self.path, true, error))?;
        if !current.same_data(&self.stamp) || named != self.handle {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(())
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.check_private_copy()?;
        match &self.backing {
            Some(backing) => backing.check_unchanged(),
            None => Ok(()),
        }
    }

    fn set_files(&self) -> Vec<PathBuf> {
        self.backing
            .as_ref()
            .map_or_else(Vec::new, |backing| backing.set_files())
    }

    fn host_window(&self) -> Option<Result<HostWindow, ArchiveError>> {
        let reopen = || -> Result<HostWindow, ArchiveError> {
            let file =
                open_regular(&self.path).map_err(|error| look_failed(&self.path, true, error))?;
            if Handle::from_file(file.try_clone()?)? != self.handle
                || !SourceStamp::of(&file)?.same_data(&self.stamp)
            {
                return Err(ArchiveError::SourceChanged);
            }
            Ok(HostWindow {
                path: self.path.clone(),
                file,
                window: SourceWindow::whole(self.length),
                slot: None,
            })
        };
        Some(reopen())
    }
}

impl Drop for Spool {
    fn drop(&mut self) {
        // The folder, dropped last, removes the copy with itself.
        live::forget(&self.path);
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
            .charge_read(self.source.stored_bytes(self.position, read as u64))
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

/// Counts the bytes a provider reads from its file while it opens, as it
/// reads them, so the traversal can charge an attempt that fails as well
/// as one that opens. A provider that does not meter its reads (see
/// [`ArchiveProvider::meters_reads`](super::registry::ArchiveProvider::meters_reads))
/// is charged what its session reports, or one pass of its file.
#[derive(Clone, Debug, Default)]
pub struct ReadMeter {
    read: Arc<AtomicU64>,
    /// Metadata decoders share the traversal that owns this attempt.
    /// A standalone provider still uses the per-open archive limits.
    pub(in crate::archive) traversal: Option<TraversalBudget>,
}

impl ReadMeter {
    fn for_listing(budget: &TraversalBudget) -> Self {
        Self {
            read: Arc::default(),
            traversal: Some(budget.clone()),
        }
    }
    pub fn add(&self, bytes: u64) {
        self.read.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn total(&self) -> u64 {
        self.read.load(Ordering::Relaxed)
    }

    /// The counter itself, for a reader that adds to a shared atomic.
    pub(crate) fn counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.read)
    }
}

/// Read up to `buffer.len()` bytes of `file` at `offset`, never past
/// `length`, the length the source was opened with.
pub(in crate::archive) fn read_file_at(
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

/// A new private folder of the process session for one copy. Its file
/// name comes from an entry's name, which an archive may encrypt, and its
/// bytes may be decrypted, so the folder is recorded as sensitive: a
/// recovery scan counts it and never shows what it holds.
fn private_folder() -> Result<PrivateFolder, ArchiveError> {
    let session = super::temporary::process_session()
        .map_err(|error| ArchiveError::Io(format!("no private spool folder: {error}")))?;
    Ok(session.private_folder("spool", Sensitivity::Sensitive)?)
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

/// Remove every private copy this process still holds, with its folder,
/// for a process that is about to exit on a signal, such as Ctrl-C in the
/// CLI, so a partial or decrypted copy does not outlive it; the copies'
/// owners are not told. Each folder is dropped, which closes its handle and
/// removes it through the session. While the returned guard is held no new
/// copy can be made, so a process that exits holding it leaves none behind.
/// End the session afterwards with
/// [`end_process_session`](super::temporary::end_process_session).
pub fn remove_private_copies() -> PrivateCopiesRemoved {
    let mut copies = live::lock();
    remove_listed(std::mem::take(&mut *copies));
    PrivateCopiesRemoved { _copies: copies }
}

/// Holds back new private copies; see [`remove_private_copies`].
#[must_use = "new copies can be made again once this is dropped"]
pub struct PrivateCopiesRemoved {
    _copies: std::sync::MutexGuard<'static, Vec<(PathBuf, SharedFolder)>>,
}

/// A private folder of the process session for other work that a process
/// ending on a signal must not leave behind, such as the copy of a large
/// ZIP directory. It is listed with the private copies, so
/// [`remove_private_copies`] removes it too, and so the CLI's session folder
/// can go after an interrupt. Dropping it removes the folder.
#[derive(Debug)]
pub(in crate::archive) struct ListedFolder {
    path: PathBuf,
    _folder: SharedFolder,
}

impl ListedFolder {
    /// Create a folder for `purpose` and, in it, what `make` creates, both
    /// under the lock of the list.
    pub(in crate::archive) fn create<T>(
        purpose: &str,
        sensitivity: Sensitivity,
        make: impl FnOnce(&PrivateFolder) -> io::Result<T>,
    ) -> Result<(Self, T), ArchiveError> {
        let (folder, path, made) = live::create(|| {
            let session = super::temporary::process_session()
                .map_err(|error| ArchiveError::Io(format!("no private folder: {error}")))?;
            let folder = session.private_folder(purpose, sensitivity)?;
            // Dropping the folder on a failure removes it.
            let made = make(&folder)?;
            let path = folder.path().to_owned();
            Ok((folder, path, made))
        })?;
        Ok((
            Self {
                path,
                _folder: folder,
            },
            made,
        ))
    }

    #[cfg(test)]
    pub(in crate::archive) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ListedFolder {
    fn drop(&mut self) {
        // The folder, dropped after this, is removed with its last holder.
        live::forget(&self.path);
    }
}

/// Remove the listed copy or folder at `path` as [`remove_private_copies`]
/// does, without holding back other copies; true when it was listed.
#[cfg(test)]
pub(in crate::archive) fn remove_listed_at(path: &Path) -> bool {
    let taken = live::take(|listed| listed == path);
    let listed = !taken.is_empty();
    remove_listed(taken);
    listed
}

fn remove_listed(copies: Vec<(PathBuf, SharedFolder)>) {
    for (_, folder) in copies {
        drop(folder.lock().unwrap_or_else(PoisonError::into_inner).take());
    }
}

/// The private copies this process holds, by path and folder. A copy is
/// created and listed under the same lock, so whoever removes the listed
/// copies while holding it misses none.
mod live {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use super::super::ArchiveError;
    use super::super::temporary::PrivateFolder;
    use super::SharedFolder;

    static COPIES: Mutex<Vec<(PathBuf, SharedFolder)>> = Mutex::new(Vec::new());

    pub(super) fn lock() -> MutexGuard<'static, Vec<(PathBuf, SharedFolder)>> {
        COPIES.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Create a folder and what is in it with `make` and list the folder
    /// under `path`.
    pub(super) fn create<T>(
        make: impl FnOnce() -> Result<(PrivateFolder, PathBuf, T), ArchiveError>,
    ) -> Result<(SharedFolder, PathBuf, T), ArchiveError> {
        let mut copies = lock();
        let (folder, path, made) = make()?;
        let folder = Arc::new(Mutex::new(Some(folder)));
        copies.push((path.clone(), Arc::clone(&folder)));
        Ok((folder, path, made))
    }

    pub(super) fn forget(path: &Path) {
        // Dropped after the lock is released: dropping the last holder of
        // a folder removes it.
        let forgotten: Vec<_> = {
            let mut copies = lock();
            let (forgotten, kept) = std::mem::take(&mut *copies)
                .into_iter()
                .partition(|(copy, _)| copy == path);
            *copies = kept;
            forgotten
        };
        drop(forgotten);
    }

    /// Forget and return the copies `select` picks.
    #[cfg(test)]
    pub(super) fn take(select: impl Fn(&Path) -> bool) -> Vec<(PathBuf, SharedFolder)> {
        let mut copies = lock();
        let (taken, kept) = std::mem::take(&mut *copies)
            .into_iter()
            .partition(|(path, _)| select(path));
        *copies = kept;
        taken
    }

    #[cfg(test)]
    pub(super) fn holds(path: &Path) -> bool {
        lock().iter().any(|(copy, _)| copy == path)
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

/// Move the change time of the file at `path` without touching its bytes,
/// length or modification time, as a change of its permissions does.
/// Setting a file's mode moves its ctime on Unix; on Windows, setting its
/// read-only attribute and clearing it again moves its ChangeTime and not
/// its LastWriteTime.
#[cfg(test)]
pub(in crate::archive) fn touch_status(path: &Path) {
    // The change time has the clock's resolution: leave it time to move.
    std::thread::sleep(std::time::Duration::from_millis(20));
    let permissions = std::fs::metadata(path).unwrap().permissions();
    #[cfg(windows)]
    {
        let mut read_only = permissions.clone();
        read_only.set_readonly(true);
        std::fs::set_permissions(path, read_only).unwrap();
    }
    std::fs::set_permissions(path, permissions).unwrap();
}

/// A change of a file's status, with its name.
#[cfg(test)]
pub(in crate::archive) type StatusChange = (&'static str, fn(&Path));

/// What changes the status of a file and not its data: its permissions, a
/// hard link and, on macOS, the attributes that the system writes on its own
/// when the user opens a file, clears a download or adds a tag.
#[cfg(test)]
pub(in crate::archive) fn status_changes() -> Vec<StatusChange> {
    #[cfg(target_os = "macos")]
    fn set(path: &Path, name: &str) {
        std::thread::sleep(std::time::Duration::from_millis(20));
        rustix::fs::lsetxattr(path, name, b"noted", rustix::fs::XattrFlags::empty()).unwrap();
    }
    vec![
        ("permissions", touch_status),
        ("hard link", |path| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let link = path.with_extension("second name");
            std::fs::hard_link(path, &link).unwrap();
            std::fs::remove_file(link).unwrap();
        }),
        #[cfg(target_os = "macos")]
        ("last used", |path| set(path, "com.apple.lastuseddate#PS")),
        #[cfg(target_os = "macos")]
        ("quarantine", |path| set(path, "com.apple.quarantine")),
        #[cfg(target_os = "macos")]
        ("tags", |path| {
            set(path, "com.apple.metadata:_kMDItemUserTags");
        }),
    ]
}
