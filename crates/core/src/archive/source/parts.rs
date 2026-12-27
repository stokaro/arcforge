//! Archives stored in several files (#84): the files beside the selected
//! one that a provider may resolve, and the files of one archive held as a
//! single source.
//!
//! [`SidecarAccess`] is what an open passes to a provider for the file the
//! user selected: the [`SidecarResolver`] built from the open's policy, the
//! traversal budget, and the selected file's identity. A layer inside
//! another archive gets none, so an archive split across files opens only
//! from the files themselves.
//!
//! [`Parts`] holds the files of one archive in order. Each part is held
//! open only while it is read, at most [`MAX_OPEN_PARTS`] at once across
//! the set; reopening one goes through the resolver again and must find the
//! same file, unchanged. One [`Parts::check_unchanged`] covers every part.
//! [`PartReader`] reads one part for a provider that parses each file of a
//! set on its own, as RAR volumes are; [`JoinedSource`] reads the parts as
//! one run of bytes, as a numbered byte split is.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use super::super::stamp::{Facts, KeptStamp, SourceStamp};
use super::super::{ArchiveError, CancellationToken};
use super::{
    FileKey, HostFile, HostWindow, ReadSource, SidecarFound, SidecarKind, SidecarPolicy,
    SidecarReference, SidecarRequest, SidecarResolver, SidecarSeal, SourceIdentity,
    TraversalBudget, TraversalLimits,
};

/// Part files held open at once across one set. A set is read front to
/// back, so the part used longest ago is the one closed.
pub const MAX_OPEN_PARTS: usize = 32;

/// What a provider may use to open the other files of an archive split
/// across files: the resolver built from the open's policy, the traversal
/// budget the open runs under, and the selected file's identity, which
/// starts every chain so the selected file is never resolved again as one
/// of its own parts.
#[derive(Clone, Debug)]
pub struct SidecarAccess {
    pub resolver: Arc<SidecarResolver>,
    pub budget: TraversalBudget,
    pub selected: FileKey,
}

impl SidecarAccess {
    /// How an archive that ArcForge wrote reaches the files beside `path`,
    /// with no deadline, as the user is waiting for it.
    pub(in crate::archive) fn written(
        path: &Path,
        file: &File,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        Ok(Self {
            resolver: Arc::new(SidecarResolver::new(SidecarPolicy::siblings_of(path))),
            budget: TraversalBudget::new(
                TraversalLimits {
                    time_limit: Duration::MAX,
                    ..TraversalLimits::default()
                },
                cancel,
            ),
            selected: FileKey::of(file)?,
        })
    }
}

impl HostFile {
    /// The identity of the open file.
    pub(in crate::archive) fn key(&self) -> Result<FileKey, ArchiveError> {
        FileKey::of(&self.file)
    }

    /// The length and times the file has had since it was opened, as last
    /// checked ([`KeptStamp`]).
    pub(in crate::archive) fn stamp(&self) -> SourceStamp {
        self.stamp.get()
    }
}

/// Where a part came from, to open it again.
#[derive(Clone, Debug)]
enum Origin {
    /// The file the user opened.
    Selected,
    /// A name the resolver resolved, as this kind of sidecar.
    Resolved {
        kind: SidecarKind,
        reference: SidecarReference,
        /// The file as it was resolved, which a reopening must find.
        seal: Box<SidecarSeal>,
        /// Where it was found: a reopening opens that file, by its path,
        /// and resolves nothing again.
        found: SidecarFound,
    },
}

/// The files of one archive, in order, and which of them are open now.
#[derive(Debug)]
pub struct Parts {
    resolver: Arc<SidecarResolver>,
    /// What a part opened again is resolved under: the open's count of
    /// handles, without its limits or deadline.
    reopening: TraversalBudget,
    read: Arc<AtomicU64>,
    max_open: usize,
    open: Mutex<VecDeque<Weak<PartFile>>>,
    peak: AtomicUsize,
    files: Mutex<Vec<Arc<PartFile>>>,
}

impl Parts {
    /// An empty set whose parts come from `resolver`; every byte read from
    /// them is added to `read`. A part opened again later takes a place in
    /// `budget`'s count of handles, as the open's own did.
    pub fn new(
        resolver: Arc<SidecarResolver>,
        read: Arc<AtomicU64>,
        budget: &TraversalBudget,
    ) -> Arc<Self> {
        let max_open = MAX_OPEN_PARTS
            .min(resolver.policy().max_open_handles)
            .max(1);
        Arc::new(Self {
            resolver,
            reopening: budget.for_reopening(),
            read,
            max_open,
            open: Mutex::new(VecDeque::new()),
            peak: AtomicUsize::new(0),
            files: Mutex::new(Vec::new()),
        })
    }

    pub fn resolver(&self) -> &Arc<SidecarResolver> {
        &self.resolver
    }

    /// Add the file the user selected, with the handle the open was given.
    pub fn push_selected(
        self: &Arc<Self>,
        path: &Path,
        file: File,
    ) -> Result<Arc<PartFile>, ArchiveError> {
        let key = FileKey::of(&file)?;
        let host = Arc::new(HostFile::from_open(path.to_owned(), file, None, true)?);
        Ok(self.push(Origin::Selected, host, key))
    }

    /// Resolve `reference` as `kind` with `chain` (the identities of the
    /// files this one is reached from) and add it.
    pub fn resolve(
        self: &Arc<Self>,
        kind: SidecarKind,
        reference: SidecarReference,
        chain: &[FileKey],
        budget: &TraversalBudget,
    ) -> Result<Arc<PartFile>, ArchiveError> {
        let resolved = self.resolver.resolve(
            &SidecarRequest {
                kind,
                reference: reference.clone(),
                chain,
                expect: None,
            },
            budget,
        )?;
        let host = Arc::clone(resolved.host());
        Ok(self.push(
            Origin::Resolved {
                kind,
                reference,
                seal: Box::new(resolved.seal.clone()),
                found: resolved.found,
            },
            host,
            resolved.key,
        ))
    }

    fn push(self: &Arc<Self>, origin: Origin, host: Arc<HostFile>, key: FileKey) -> Arc<PartFile> {
        let file = Arc::new(PartFile {
            parts: Arc::downgrade(self),
            read: Arc::clone(&self.read),
            path: host.path().to_owned(),
            origin,
            key,
            stamp: host.stamp.duplicate(),
            length: host.len(),
            slot: Mutex::new(Some(host)),
        });
        self.admit(&file);
        self.files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Arc::clone(&file));
        file
    }

    /// Every part added, in the order they were added.
    pub fn files(&self) -> Vec<Arc<PartFile>> {
        self.files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Take `file` out of the set again, closing it: a file resolved as a
    /// candidate that turned out not to belong to the set.
    pub fn forget(&self, file: &Arc<PartFile>) {
        self.files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|held| !Arc::ptr_eq(held, file));
        let this = Arc::downgrade(file);
        self.open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|held| !held.ptr_eq(&this));
        file.slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }

    /// Fail with `SourceChanged` once any part is no longer the file that
    /// was opened, or has changed.
    pub fn check_unchanged(&self) -> Result<(), ArchiveError> {
        for file in self.files() {
            file.check_unchanged()?;
        }
        Ok(())
    }

    /// Part files held open now.
    pub fn open_handles(&self) -> usize {
        self.files()
            .iter()
            .filter(|file| {
                file.slot
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .is_some()
            })
            .count()
    }

    /// The most part files held open at once.
    pub fn peak_handles(&self) -> usize {
        self.peak.load(Ordering::Relaxed)
    }

    /// Count `file` as open, closing the part used longest ago past the
    /// limit.
    fn admit(&self, file: &Arc<PartFile>) {
        let closing: Vec<Arc<PartFile>> = {
            let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
            let this = Arc::downgrade(file);
            open.retain(|held| held.strong_count() > 0 && !held.ptr_eq(&this));
            open.push_back(this);
            let mut closing = Vec::new();
            while open.len() > self.max_open {
                if let Some(oldest) = open.pop_front().and_then(|held| held.upgrade()) {
                    closing.push(oldest);
                }
            }
            self.peak.fetch_max(open.len(), Ordering::Relaxed);
            closing
        };
        for file in closing {
            file.slot
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
        }
    }
}

/// One file of a set: its identity, and its handle while it is open.
#[derive(Debug)]
pub struct PartFile {
    parts: Weak<Parts>,
    read: Arc<AtomicU64>,
    path: PathBuf,
    origin: Origin,
    key: FileKey,
    stamp: KeptStamp,
    length: u64,
    slot: Mutex<Option<Arc<HostFile>>>,
}

impl PartFile {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn key(&self) -> FileKey {
        self.key
    }

    /// What tells this part from another file besides its identity.
    pub(in crate::archive) fn facts(&self) -> Option<Facts> {
        self.key.facts(self.length, self.modified())
    }

    /// Modification time recorded when this part was selected.
    pub fn modified(&self) -> Option<std::time::SystemTime> {
        self.stamp.get().modified()
    }

    pub fn len(&self) -> u64 {
        self.length
    }

    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Whether the user chose this file for its name, as Choose File… or
    /// `--sidecar` does. A chosen file that is not the part the set needs
    /// is reported as a refused choice, so the user can choose again.
    pub fn chosen(&self) -> bool {
        matches!(
            self.origin,
            Origin::Resolved {
                found: SidecarFound::Chosen,
                ..
            }
        )
    }

    /// The name the user chose this file for, which the file itself may
    /// not have. `None` when it was not chosen.
    pub fn chosen_for(&self) -> Option<std::ffi::OsString> {
        match &self.origin {
            Origin::Resolved {
                reference,
                found: SidecarFound::Chosen,
                ..
            } => Some(reference.native()),
            _ => None,
        }
    }

    /// The refusal for this file when it was chosen and is not the part
    /// the set needs, for `problem`: the user is offered Choose File…
    /// again. `None` when the file was not chosen.
    pub fn refused_choice(&self, problem: &str) -> Option<ArchiveError> {
        let Origin::Resolved {
            kind,
            reference,
            found: SidecarFound::Chosen,
            ..
        } = &self.origin
        else {
            return None;
        };
        Some(ArchiveError::SidecarDenied {
            kind: kind.label(),
            reference: reference.display(),
            reason: format!("the chosen file “{}” {problem}", self.path.display()),
            selectable: true,
            native: Box::new(reference.native()),
        })
    }

    /// The open handle, opening the file again through the resolver when
    /// it was closed. A different or changed file fails with
    /// `SourceChanged`.
    fn host(self: &Arc<Self>) -> Result<Arc<HostFile>, ArchiveError> {
        if let Some(host) = &*self.slot.lock().unwrap_or_else(PoisonError::into_inner) {
            return Ok(Arc::clone(host));
        }
        let host = self.reopen()?;
        {
            let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(held) = &*slot {
                return Ok(Arc::clone(held));
            }
            *slot = Some(Arc::clone(&host));
        }
        if let Some(parts) = self.parts.upgrade() {
            parts.admit(self);
        }
        Ok(host)
    }

    fn reopen(&self) -> Result<Arc<HostFile>, ArchiveError> {
        let host = match &self.origin {
            Origin::Selected => {
                let host = HostFile::open_selected(&self.path)
                    .map_err(|error| super::look_failed(&self.path, true, error))?;
                if host.key()? != self.key && !self.stamp.recognizes(&host.file, &host.stamp()) {
                    return Err(ArchiveError::SourceChanged);
                }
                Arc::new(host)
            }
            Origin::Resolved {
                kind,
                reference,
                seal,
                found,
            } => {
                let parts = self.parts.upgrade().ok_or(ArchiveError::SourceChanged)?;
                // Reading may come long after the open, so the open's
                // deadline does not apply; the chain's count of handles
                // does. The file read before is opened again where it
                // was found, never resolved anew.
                let resolved = parts
                    .resolver
                    .reopen(
                        &SidecarRequest {
                            kind: *kind,
                            reference: reference.clone(),
                            chain: &[],
                            expect: Some(SidecarSeal::clone(seal)),
                        },
                        &self.path,
                        *found,
                        &parts.reopening,
                    )
                    .map_err(|error| match error {
                        ArchiveError::MissingSidecar { .. }
                        | ArchiveError::SidecarDenied { .. } => {
                            match super::open_for_reading(&self.path, true) {
                                Ok(_) => ArchiveError::SourceChanged,
                                Err(error) => super::look_failed(&self.path, true, error),
                            }
                        }
                        other => other,
                    })?;
                Arc::clone(resolved.host())
            }
        };
        if !self.stamp.admits(&host.file, &host.stamp()) {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(host)
    }

    /// Fail with `SourceChanged` once the file at the part's path is no
    /// longer the one that was opened, or has changed.
    pub fn check_unchanged(&self) -> Result<(), ArchiveError> {
        let held = self
            .slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        match held {
            Some(host) => host.check_unchanged(),
            None => self.reopen().map(drop),
        }
    }

    /// Read up to `buffer.len()` bytes at `offset`, counting them.
    pub fn read_at(
        self: &Arc<Self>,
        offset: u64,
        buffer: &mut [u8],
    ) -> Result<usize, ArchiveError> {
        let count = self.host()?.read_at(offset, buffer)?;
        self.read.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }

    /// A handle of its own to the whole file, checked to be the part that
    /// was opened.
    pub fn host_window(self: &Arc<Self>) -> Result<HostWindow, ArchiveError> {
        self.host()?
            .host_window()
            .ok_or_else(|| ArchiveError::Unsupported("the part is not a file".into()))?
    }

    /// A reader of the part from `start`, for a provider that parses it.
    pub fn reader(self: &Arc<Self>, start: u64) -> PartReader {
        PartReader {
            file: Arc::clone(self),
            start,
            position: 0,
        }
    }
}

/// One part as a provider reads it: positions count from `start`, such as
/// where an archive begins after a program, and every byte read is counted.
pub struct PartReader {
    file: Arc<PartFile>,
    start: u64,
    position: u64,
}

impl Read for PartReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let at = self
            .start
            .checked_add(self.position)
            .ok_or_else(|| io::Error::other("read past the largest offset"))?;
        let count = self.file.read_at(at, buffer).map_err(io::Error::other)?;
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for PartReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let length = self.file.length.saturating_sub(self.start);
        let position = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(delta) => length.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek outside the part"))?;
        self.position = position;
        Ok(position)
    }
}

/// One part as a source of its own, for a reader that places the files of
/// its set itself.
#[derive(Debug)]
pub struct PartSource {
    file: Arc<PartFile>,
    /// A part is opened again through its set, which must not go first.
    _parts: Arc<Parts>,
    identity: SourceIdentity,
}

impl PartSource {
    pub fn new(parts: Arc<Parts>, file: Arc<PartFile>) -> Self {
        Self {
            identity: SourceIdentity::file(file.path(), file.len()),
            _parts: parts,
            file,
        }
    }
}

impl ReadSource for PartSource {
    fn len(&self) -> u64 {
        self.file.len()
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        self.file.read_at(offset, buffer)
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.file.check_unchanged()
    }

    fn set_files(&self) -> Vec<PathBuf> {
        vec![self.file.path().to_owned()]
    }

    fn host_window(&self) -> Option<Result<HostWindow, ArchiveError>> {
        Some(self.file.host_window())
    }
}

impl SourceIdentity {
    /// The identity of parts read as one: the first part's file, with the
    /// joined length, named for display by the first and last part.
    fn joined(first: &Path, files: &[Arc<PartFile>]) -> Self {
        let length = files
            .iter()
            .map(|file| file.length)
            .fold(0, u64::saturating_add);
        let mut path = first.to_string_lossy().into_owned();
        if let Some(last) = files.last().filter(|_| files.len() > 1) {
            let last = last
                .path()
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            path = format!("{path} to {last} ({} parts)", files.len());
        }
        Self {
            layers: vec![super::SourceLayer::File {
                path,
                length,
                native: first.to_owned(),
            }],
        }
    }
}

/// The parts of a set read as one run of bytes, each at the offset where
/// the parts before it end.
#[derive(Debug)]
pub struct JoinedSource {
    parts: Arc<Parts>,
    files: Vec<Arc<PartFile>>,
    /// Where each part starts in the joined bytes.
    starts: Vec<u64>,
    /// How many bytes at the start of each part are left out: none past the
    /// end of the list.
    skips: Vec<u64>,
    length: u64,
    identity: SourceIdentity,
    /// The provider reads the parts where they are, without a private copy.
    in_place: Option<super::InPlaceSet>,
    /// The error for the part after the last one, which is not there.
    next: Option<ArchiveError>,
}

impl JoinedSource {
    /// The parts of `parts`, in the order they were added. Their lengths
    /// were read when each was opened and are checked again on every read.
    pub fn new(parts: Arc<Parts>) -> Result<Self, ArchiveError> {
        Self::with_skips(parts, &[])
    }

    /// The parts of `parts` without the first bytes of each, which `skips`
    /// counts: a header that only says that the part follows another one.
    pub(in crate::archive) fn with_skips(
        parts: Arc<Parts>,
        skips: &[u64],
    ) -> Result<Self, ArchiveError> {
        let files = parts.files();
        let mut starts = Vec::with_capacity(files.len());
        let mut length = 0u64;
        for (index, file) in files.iter().enumerate() {
            starts.push(length);
            let skip = skips.get(index).copied().unwrap_or(0);
            let kept = file.length.checked_sub(skip).ok_or_else(|| {
                ArchiveError::InvalidArchive("a part is shorter than its header".into())
            })?;
            length = length.checked_add(kept).ok_or_else(|| {
                ArchiveError::LimitExceeded("joined parts past 2^64 bytes".into())
            })?;
        }
        let first = files
            .first()
            .ok_or_else(|| ArchiveError::InvalidArchive("a split file with no parts".into()))?;
        let identity = SourceIdentity::joined(first.path(), &files);
        Ok(Self {
            parts,
            files,
            starts,
            skips: skips.to_vec(),
            length,
            identity,
            in_place: None,
            next: None,
        })
    }

    pub(super) fn followed_by(mut self, missing: ArchiveError) -> Self {
        self.next = Some(missing);
        self
    }

    /// The error for the part that is missing after the last one, when the
    /// archive in the parts goes on there. The last part of a set may be
    /// shorter than the others, and then nothing follows it.
    pub(in crate::archive) fn missing_end(&self) -> Result<Option<ArchiveError>, ArchiveError> {
        let cut = match self.files.as_slice() {
            [first, .., last] => first.len() == last.len(),
            _ => true,
        };
        Ok(match &self.next {
            Some(missing) if cut && super::cut::goes_on(self)? => Some(missing.clone()),
            _ => None,
        })
    }

    /// Have a provider that can read the parts where they are do so. The
    /// archive is read only then.
    pub(in crate::archive) fn read_in_place(mut self) -> Self {
        if self.files.len() > 1 {
            let files = self.files.iter().map(|file| {
                let name = file.path().file_name().unwrap_or_default();
                (name.to_string_lossy().into_owned(), file.length)
            });
            self.in_place = Some(super::InPlaceSet {
                volumes: self.files.len(),
                total: self.files.iter().map(|file| file.length).sum(),
                details: super::split_zip::set_details(files.collect(), 0),
                selected: Arc::clone(&self.files[0]),
            });
        }
        self
    }

    pub fn parts(&self) -> &Arc<Parts> {
        &self.parts
    }
}

impl ReadSource for JoinedSource {
    fn len(&self) -> u64 {
        self.length
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        if offset >= self.length || buffer.is_empty() {
            return Ok(0);
        }
        let index = self.starts.partition_point(|&start| start <= offset) - 1;
        let file = &self.files[index];
        let skip = self.skips.get(index).copied().unwrap_or(0);
        let within = offset - self.starts[index] + skip;
        let available = usize::try_from(file.length - within).unwrap_or(usize::MAX);
        let take = buffer.len().min(available);
        let mut filled = 0;
        while filled < take {
            let count = file.read_at(within + filled as u64, &mut buffer[filled..take])?;
            if count == 0 {
                // The part is shorter than when it was opened.
                return Err(ArchiveError::SourceChanged);
            }
            filled += count;
        }
        Ok(filled)
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.parts.check_unchanged()
    }

    fn check_unchanged_in(&self, offset: u64, length: u64) -> Result<(), ArchiveError> {
        let end = offset.saturating_add(length.max(1));
        let first = self.starts.partition_point(|&start| start <= offset);
        self.files[first.saturating_sub(1)..]
            .iter()
            .zip(&self.starts[first.saturating_sub(1)..])
            .take_while(|&(_, &start)| start < end)
            .try_for_each(|(file, _)| file.check_unchanged())
    }

    /// A split of one part is that file, which a provider can read itself.
    fn host_window(&self) -> Option<Result<super::HostWindow, ArchiveError>> {
        match self.files.as_slice() {
            [only] => Some(only.host_window()),
            _ => None,
        }
    }

    fn joined_parts(&self) -> usize {
        self.files.len()
    }

    fn in_place_set(&self) -> Option<&super::InPlaceSet> {
        self.in_place.as_ref()
    }

    fn set_files(&self) -> Vec<PathBuf> {
        self.files
            .iter()
            .map(|file| file.path().to_owned())
            .collect()
    }

    fn joined_modified(&self) -> Option<std::time::SystemTime> {
        self.files
            .iter()
            .filter_map(|file| file.stamp.get().modified())
            .max()
    }
}
