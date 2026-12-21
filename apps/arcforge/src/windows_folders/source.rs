//! Translate the checked folder index and bounded readers into Cloud Files
//! entries. The helper has no password store and never asks for a password.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::Duration;

use arcforge_core::archive::folder_index::{FolderIndex, FolderPlatform, ItemId};
use arcforge_core::archive::{
    ArchiveLimits, CacheLimits, CancellationToken, DecodedCache, EntryKind, ExtractionLimits,
    FilenamePolicy, PositionedReads, open_archive,
};
use arcforge_platform_windows::archive_folders::{Entry, Source};

const CACHE: CacheLimits = CacheLimits {
    max_files: 64,
    max_bytes: 1024 * 1024 * 1024,
};

pub(super) struct Archive {
    index: FolderIndex,
    reads: PositionedReads,
    cache: Mutex<DecodedCache>,
    omitted: AtomicU64,
}

fn entry_id(value: u64) -> io::Result<ItemId> {
    usize::try_from(value)
        .ok()
        .and_then(ItemId::new)
        .ok_or_else(|| io::Error::other("Invalid archive item."))
}

impl Archive {
    pub(super) fn load(
        path: &Path,
        expected: Option<(&str, Option<&str>)>,
        cancel: &CancellationToken,
    ) -> io::Result<Self> {
        let limits = ArchiveLimits::user_started();
        let snapshot = open_archive(path, &FilenamePolicy::default(), &limits, cancel)
            .map_err(io::Error::other)?;
        if let Some((revision, interpretation)) = expected {
            let current = snapshot
                .location
                .as_ref()
                .and_then(|loc| loc.current())
                .map(|layer| layer.interpretation.id.as_str());
            if revision != snapshot.metadata_revision || current != interpretation {
                return Err(io::Error::other("The archive changed. Open it again."));
            }
        }
        if snapshot.names_encrypted() {
            return Err(io::Error::other(
                "Use Extract for password-protected names.",
            ));
        }
        let index = FolderIndex::build(
            &snapshot,
            FolderPlatform::Windows,
            &ExtractionLimits::default(),
            cancel,
        )
        .map_err(io::Error::other)?;
        let cache =
            DecodedCache::for_folder(snapshot, CACHE, &limits, cancel).map_err(io::Error::other)?;
        Ok(Self {
            omitted: AtomicU64::new(index.omissions().len() as u64),
            index,
            reads: cache.direct_reads().clone(),
            cache: Mutex::new(cache),
        })
    }

    pub(super) fn omitted(&self) -> u64 {
        self.omitted.load(Ordering::Acquire)
    }
}

impl Source for Archive {
    fn current(&self) -> bool {
        self.reads.check_source().is_ok()
    }

    fn children(&self, parent: u64) -> io::Result<Vec<Entry>> {
        let children = self
            .index
            .children(entry_id(parent)?)
            .ok_or_else(|| io::Error::other("Missing archive directory."))?;
        let mut rows = Vec::with_capacity(children.len());
        for &id in children {
            let item = self
                .index
                .item(id)
                .ok_or_else(|| io::Error::other("Missing archive entry."))?;
            let size = match item.kind {
                EntryKind::Directory => None,
                EntryKind::File
                    if !item.encrypted
                        && item.data_entry.is_some()
                        && item.size.is_some_and(|size| size <= CACHE.max_bytes) =>
                {
                    item.size
                }
                _ => {
                    // Explorer would retain decrypted bytes even if the
                    // helper crashed. Do not publish a locked or fake file.
                    self.omitted.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
            };
            rows.push(Entry {
                id: id.get() as u64,
                name: item.name().into(),
                size,
                modified: item.modified.utc_seconds,
            });
        }
        Ok(rows)
    }

    fn read(
        &self,
        id: u64,
        offset: u64,
        count: usize,
        canceled: Arc<AtomicBool>,
    ) -> io::Result<Vec<u8>> {
        let id = entry_id(id)?;
        let item = self
            .index
            .item(id)
            .filter(|e| !e.encrypted && e.kind == EntryKind::File)
            .ok_or_else(|| io::Error::from(io::ErrorKind::PermissionDenied))?;
        let entry = item
            .data_entry
            .ok_or_else(|| io::Error::other("Missing archive payload."))?;
        let len = item
            .size
            .ok_or_else(|| io::Error::other("Unknown file size."))?;
        if count > 1024 * 1024
            || len
                .checked_sub(offset)
                .is_none_or(|left| left < count as u64)
        {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        let token = CancellationToken::from_shared_flag(canceled);
        let limits = ArchiveLimits::default();
        // Cloud Files may keep the bytes after this callback. A positioned
        // read of a stored ZIP member only verifies a range, so hydrate
        // from the same complete, checked stream as a compressed member.
        let mut cache = loop {
            if token.is_cancelled() {
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            match self.cache.try_lock() {
                Ok(cache) => break cache,
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
                Err(TryLockError::Poisoned(_)) => {
                    return Err(io::Error::other("Decoded archive cache unavailable."));
                }
            }
        };
        let mut bytes = Vec::with_capacity(count);
        while bytes.len() < count {
            let at = offset + bytes.len() as u64;
            let left = count - bytes.len();
            let part = if let Some(bytes) = cache
                .read_at(entry, at, left, &limits, &token)
                .map_err(io::Error::other)?
            {
                bytes
            } else {
                cache
                    .prepare_folder_read(&self.index, id, &token)
                    .map_err(io::Error::other)?;
                cache
                    .read_at(entry, at, left, &limits, &token)
                    .map_err(io::Error::other)?
                    .ok_or_else(|| io::Error::other("Missing decoded archive entry."))?
            };
            if part.is_empty() || part.len() > left {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
            }
            bytes.extend_from_slice(&part);
        }
        Ok(bytes)
    }
}
