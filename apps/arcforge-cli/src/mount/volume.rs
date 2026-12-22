//! Adapt one core index to Linux metadata and byte reads. Within one view
//! the item number is one-based. The nested folder adapter scopes it to
//! a mount-wide inode before handing it to the kernel.

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};

mod direct;
mod nested;
mod relocation;
use direct::{Direct, Readers};
mod session;
use super::decoder::Lane;
use super::stream::Mode;
pub(super) use session::Volume;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use arcforge_core::archive::folder_index::{FolderIndex, FolderItem, FolderPlatform, ItemId};
use arcforge_core::archive::{
    ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot, CacheLimits, CancellationToken,
    DecodedCache, EntryId, EntryKind, ExtractionLimits, FilenamePolicy, FolderReaders,
    PositionedMember, PositionedReads, ProtectedFolderReads, StreamLimits, TraversalBudget,
    open_archive_with_password,
};
use fuser::{Errno, FileAttr, FileType, INodeNo};
use rustix::process::{getegid, geteuid};

const CACHE: CacheLimits = CacheLimits {
    max_files: 64,
    max_bytes: 1024 * 1024 * 1024,
};

/// Files that decode at the same time. Each takes a decoder's memory. Their
/// private copies share the limit of [`CACHE`].
pub(super) const READERS: usize = 3;

struct PublicFiles {
    reads: PositionedReads,
    decoded: FolderReaders,
}

pub(super) struct View {
    generation: u64,
    single: bool,
    index: FolderIndex,
    interpretation: Option<String>,
    // A folder with hidden names has no disk cache at all. In a mixed
    // archive the public files keep their normal access path.
    public: Option<PublicFiles>,
    private: Option<ProtectedFolderReads>,
    readers: Arc<Mutex<Readers>>,
    modified: SystemTime,
    uid: u32,
    gid: u32,
    pub disk_bytes: u64,
    pub entries: u64,
}

pub(super) struct File {
    pub ino: INodeNo,
    /// What a decoder needs after the program closed the file.
    pub(super) member: Member,
    entry: EntryId,
    pub(super) len: u64,
    direct: Option<RwLock<Direct>>,
    pub(super) protected: bool,
    pub(super) mode: Mutex<Mode>,
}

#[derive(Clone, Copy)]
pub(super) struct Member {
    ino: INodeNo,
    item: ItemId,
}

impl File {
    #[cfg(test)]
    pub(super) fn reader_probe(&self) -> std::sync::Weak<PositionedMember> {
        self.direct.as_ref().unwrap().read().unwrap().member.clone()
    }

    pub fn is_direct(&self) -> bool {
        self.direct.is_some()
    }

    /// The reads that share a decode, or the one window of protected files.
    pub fn lane(&self) -> Lane {
        (!self.protected).then_some((nested::base(self.ino), self.entry))
    }
}

pub(super) fn errno(error: ArchiveError) -> Errno {
    match error {
        ArchiveError::Cancelled => Errno::EINTR,
        ArchiveError::SourceChanged => Errno::ESTALE,
        ArchiveError::WrongPassword { .. } | ArchiveError::PasswordRequired { .. } => Errno::EACCES,
        ArchiveError::LimitExceeded(_) => Errno::EFBIG,
        ArchiveError::SpoolSpace { .. } => Errno::ENOSPC,
        ArchiveError::Unsupported(_) | ArchiveError::UnsupportedLayout(_) => Errno::ENOTSUP,
        _ => Errno::EIO,
    }
}

fn id(ino: INodeNo) -> Result<ItemId, Errno> {
    usize::try_from(ino.0)
        .ok()
        .and_then(ItemId::new)
        .ok_or(Errno::ENOENT)
}

fn inode(id: ItemId) -> INodeNo {
    INodeNo(id.get() as u64)
}

fn timestamp(seconds: i64) -> Option<SystemTime> {
    let span = Duration::from_secs(seconds.unsigned_abs());
    if seconds < 0 {
        UNIX_EPOCH.checked_sub(span)
    } else {
        UNIX_EPOCH.checked_add(span)
    }
}

impl View {
    fn open(
        path: &Path,
        cancel: &CancellationToken,
        generation: u64,
        password: Option<&ArchivePassword>,
    ) -> Result<Self, ArchiveError> {
        let limits = ArchiveLimits::user_started();
        let snapshot = open_archive_with_password(
            path,
            &FilenamePolicy::default(),
            &limits,
            cancel,
            password,
        )?;
        Self::from_snapshot(path, snapshot, &limits, None, generation, cancel, password)
    }

    /// `child` bounds the view of a nested archive. Such a view never gets
    /// a password: the consent covers the archive the user unlocked.
    fn from_snapshot(
        path: &Path,
        snapshot: ArchiveSnapshot,
        limits: &ArchiveLimits,
        child: Option<&TraversalBudget>,
        generation: u64,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
    ) -> Result<Self, ArchiveError> {
        let mut plan = ExtractionLimits::default();
        let cache_limits = if let Some(budget) = child {
            budget.check()?;
            plan.stream.operation_timeout = budget.remaining_time();
            plan.stream.max_entries = limits.max_entries;
            plan.max_output_paths = usize::try_from(limits.max_entries).unwrap_or(usize::MAX);
            plan.max_plan_bytes =
                usize::try_from(budget.remaining_metadata()).unwrap_or(usize::MAX);
            nested::CHILD_CACHE
        } else {
            CACHE
        };
        let entries = snapshot.entries.len() as u64;
        let single = snapshot.source_files().len() == 1;
        let interpretation = snapshot
            .location
            .as_ref()
            .and_then(|location| location.current())
            .map(|layer| layer.interpretation.id.clone());
        let index = FolderIndex::build(&snapshot, FolderPlatform::Linux, &plan, cancel)?;
        let metadata = fs::metadata(path).map_err(|_| ArchiveError::SourceChanged)?;
        // A positioned reader validates the original directory again. It
        // spends the rest of the lookup budget after indexing, even on ZIP.
        let mut checks = limits.clone();
        if let Some(budget) = child {
            budget.check()?;
            checks.operation_timeout = checks.operation_timeout.min(budget.remaining_time());
            checks.max_read_bytes = checks.max_read_bytes.min(budget.remaining_read());
        }
        let private = password
            .map(|_| snapshot.protected_folder_reads(&checks, cancel))
            .transpose()?;
        let public = if snapshot.names_encrypted() {
            if private.is_none() {
                return Err(ArchiveError::PasswordRequired { entry_id: None });
            }
            None
        } else {
            let cache = DecodedCache::for_folder(snapshot, cache_limits, &checks, cancel)?;
            Some(PublicFiles {
                reads: cache.direct_reads().clone(),
                decoded: FolderReaders::new(cache, READERS),
            })
        };
        Ok(Self {
            generation,
            readers: Arc::default(),
            single,
            index,
            interpretation,
            public,
            private,
            modified: metadata.modified().unwrap_or(UNIX_EPOCH),
            disk_bytes: metadata.len(),
            uid: geteuid().as_raw(),
            gid: getegid().as_raw(),
            entries,
        })
    }

    pub fn check_source(&self) -> Result<(), Errno> {
        match &self.private {
            Some(private) => private.check_source(),
            None => self.public_files()?.reads.check_source(),
        }
        .map_err(errno)
    }

    fn public_files(&self) -> Result<&PublicFiles, Errno> {
        self.public.as_ref().ok_or(Errno::EACCES)
    }

    fn item(&self, ino: INodeNo) -> Result<&FolderItem, Errno> {
        self.index.item(id(ino)?).ok_or(Errno::ENOENT)
    }

    pub fn lookup(&self, parent: INodeNo, name: &OsStr) -> Result<INodeNo, Errno> {
        self.check_source()?;
        if self.item(parent)?.kind != EntryKind::Directory {
            return Err(Errno::ENOTDIR);
        }
        let name = name.to_str().ok_or(Errno::ENOENT)?;
        self.index
            .lookup(id(parent)?, name)
            .map(inode)
            .ok_or(Errno::ENOENT)
    }

    pub fn lookup_attr(&self, parent: INodeNo, name: &OsStr) -> Result<FileAttr, Errno> {
        self.indexed_attr(self.lookup(parent, name)?)
    }

    pub fn attr(&self, ino: INodeNo) -> Result<FileAttr, Errno> {
        self.check_source()?;
        self.indexed_attr(ino)
    }

    // lookup and each page of readdirplus check the source once, not for
    // every inode they project from the index.
    fn indexed_attr(&self, ino: INodeNo) -> Result<FileAttr, Errno> {
        let item = self.item(ino)?;
        let (kind, perm, size) = match item.kind {
            EntryKind::Directory => (FileType::Directory, 0o500, 0),
            EntryKind::Symlink => (
                FileType::Symlink,
                0o777,
                item.link_target().ok_or(Errno::EINVAL)?.len() as u64,
            ),
            EntryKind::File => (
                FileType::RegularFile,
                0o400,
                item.size.ok_or(Errno::ENOTSUP)?,
            ),
            EntryKind::Special => return Err(Errno::ENOTSUP),
        };
        // A DOS timestamp has no time zone. Showing it as UTC would
        // shift the wall time again on a desktop outside UTC.
        let time = item
            .modified
            .utc_seconds
            .and_then(timestamp)
            .unwrap_or(self.modified);
        Ok(FileAttr {
            ino,
            size,
            blocks: size.div_ceil(512),
            kind,
            perm,
            nlink: 1,
            atime: time,
            mtime: time,
            ctime: time,
            crtime: time,
            uid: self.uid,
            gid: self.gid,
            rdev: 0,
            blksize: 4096,
            flags: 0,
        })
    }

    pub fn link(&self, ino: INodeNo) -> Result<&str, Errno> {
        self.check_source()?;
        self.item(ino)?.link_target().ok_or(Errno::EINVAL)
    }

    /// The kernel passes back the cookie of the last entry it accepted.
    /// Start there in constant time, including on a very long flat listing.
    pub fn list(
        &self,
        ino: INodeNo,
        offset: u64,
        mut full: impl FnMut(&FileAttr, u64, &str) -> bool,
    ) -> Result<(), Errno> {
        self.check_source()?;
        let current = self.item(ino)?;
        let children = self.index.children(id(ino)?).ok_or(Errno::ENOTDIR)?;
        if offset == 0 && full(&self.indexed_attr(ino)?, 1, ".") {
            return Ok(());
        }
        if offset <= 1
            && full(
                &self.indexed_attr(inode(current.parent.unwrap_or(ItemId::ROOT)))?,
                2,
                "..",
            )
        {
            return Ok(());
        }
        let start = usize::try_from(offset.saturating_sub(2)).unwrap_or(usize::MAX);
        for (n, &child) in children.iter().enumerate().skip(start) {
            let item = self.index.item(child).ok_or(Errno::EIO)?;
            if full(&self.indexed_attr(inode(child))?, n as u64 + 3, item.name()) {
                break;
            }
        }
        Ok(())
    }

    pub fn open_file(&self, ino: INodeNo, cancel: &CancellationToken) -> Result<File, Errno> {
        let item = self.item(ino)?;
        if item.kind == EntryKind::Directory {
            return Err(Errno::EISDIR);
        }
        let protected = item.encrypted || self.public.is_none();
        if protected && self.private.is_none() {
            return Err(Errno::EACCES);
        }
        let entry = item.data_entry.ok_or(Errno::ENOTSUP)?;
        let len = item.size.ok_or(Errno::ENOTSUP)?;
        let direct = if protected {
            self.check_source()?;
            None
        } else {
            self.public_files()?
                .reads
                .open(entry, &ArchiveLimits::default(), cancel)
                .map_err(errno)?
        };
        if direct.as_ref().is_some_and(|reader| reader.size() != len) {
            return Err(Errno::EIO);
        }
        Ok(File {
            ino,
            member: Member {
                ino,
                item: id(ino)?,
            },
            entry,
            protected,
            direct: direct
                .map(|member| Direct::register(&self.readers, member))
                .transpose()?
                .map(RwLock::new),
            len,
            mode: Mutex::default(),
        })
    }

    // A held file's offset and entry remain valid, but its provider still
    // checks the old path. Replace that reader once per move, on demand.
    fn reader(
        &self,
        file: &File,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<Arc<PositionedMember>>, Errno> {
        let Some(slot) = &file.direct else {
            return Ok(None);
        };
        if let Some(member) = slot.read().map_err(|_| Errno::EIO)?.current(&self.readers) {
            return Ok(Some(member));
        }
        let mut direct = slot.write().map_err(|_| Errno::EIO)?;
        if let Some(member) = direct.current(&self.readers) {
            return Ok(Some(member));
        }
        let member = self
            .public_files()?
            .reads
            .open(file.entry, limits, cancel)
            .map_err(errno)?
            .ok_or(Errno::ESTALE)?;
        if member.size() != file.len {
            return Err(Errno::ESTALE);
        }
        *direct = Direct::register(&self.readers, member)?;
        direct.current(&self.readers).map(Some).ok_or(Errno::EIO)
    }

    /// Fill a kernel request even when it spans several core ranges. A
    /// short reply before EOF can turn into zero bytes in a file manager.
    pub fn read(
        &self,
        file: &File,
        offset: u64,
        size: u32,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, Errno> {
        if cancel.is_cancelled() {
            return Err(Errno::EINTR);
        }
        let len = file.len.saturating_sub(offset).min(u64::from(size)) as usize;
        if len == 0 {
            self.check_source()?;
            return Ok(Vec::new());
        }
        // Keep a hard bound even if a future kernel requests larger buffers.
        if len > 16 * 1024 * 1024 {
            return Err(Errno::EFBIG);
        }
        let limits = ArchiveLimits::default();
        if file.protected {
            return self
                .private
                .as_ref()
                .ok_or(Errno::EACCES)?
                .read_at(file.entry, file.len, offset, len, cancel)
                .map_err(errno);
        }
        let direct = self.reader(file, &limits, cancel)?;
        let mut bytes = Vec::new();
        while bytes.len() < len {
            let at = offset + bytes.len() as u64;
            let left = len - bytes.len();
            let part = match &direct {
                Some(member) => member.read_at(at, left, &limits, cancel).map_err(errno)?,
                None => self.decoded(file, at, left, &limits, cancel)?,
            };
            if part.is_empty() || part.len() > left {
                return Err(Errno::EIO);
            }
            if bytes.is_empty() && part.len() == len {
                return Ok(part);
            }
            bytes.extend_from_slice(&part);
        }
        Ok(bytes)
    }

    /// Decode a public file straight into `sink`. Only success vouches for
    /// the bytes that are out by then.
    fn stream(
        &self,
        member: Member,
        cancel: &CancellationToken,
        sink: &mut dyn Write,
    ) -> Result<(), Errno> {
        let limits = StreamLimits::for_folders();
        self.public_files()?
            .decoded
            .stream(&self.index, member.item, &limits, cancel, &mut |_| {}, sink)
            .map_err(errno)
    }

    fn decoded(
        &self,
        file: &File,
        at: u64,
        len: usize,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, Errno> {
        self.public_files()?
            .decoded
            .read(
                &self.index,
                file.member.item,
                &StreamLimits::for_folders(),
                cancel,
                &mut |_| {},
                |cache| cache.read_at(file.entry, at, len, limits, cancel),
            )
            .and_then(|data| data)
            .map_err(errno)?
            .ok_or(Errno::EIO)
    }

    #[cfg(test)]
    pub fn cached_files(&self) -> usize {
        self.public
            .as_ref()
            .map_or(0, |files| files.decoded.files())
    }
}
