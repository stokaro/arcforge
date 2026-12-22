//! Translate the checked folder index and bounded readers into Cloud Files
//! entries. The helper has no password store and never asks for a password.

use std::io;
use std::path::Path;

use arcforge_core::archive::folder_index::{FolderIndex, FolderItem, FolderPlatform, ItemId};
use arcforge_core::archive::{
    ArchiveLimits, CacheLimits, CancellationToken, DecodedCache, EntryKind, ExtractionLimits,
    FilenamePolicy, FolderReadProgress, FolderReaders, PositionedReads, StreamLimits, open_archive,
};
use arcforge_platform_windows::archive_folders::{Entry, Source, TRANSFER_CHUNK, Transfer};

const CACHE: CacheLimits = CacheLimits {
    max_files: 64,
    max_bytes: 1024 * 1024 * 1024,
};

/// Files that decode at the same time. Each takes a decoder's memory and
/// one set of private copies.
const READERS: usize = 3;

pub(super) struct Archive {
    index: FolderIndex,
    reads: PositionedReads,
    readers: FolderReaders,
    omitted: u64,
}

/// The size of an item in Explorer, or None for a directory. Explorer
/// would retain decrypted bytes even if the helper crashed. Leave out a
/// locked file and one that cannot be read in full.
fn shown(item: &FolderItem) -> Option<Option<u64>> {
    match item.kind {
        EntryKind::Directory => Some(None),
        EntryKind::File if !item.encrypted && item.data_entry.is_some() => {
            item.size.filter(|size| *size <= CACHE.max_bytes).map(Some)
        }
        _ => None,
    }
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
        let hidden = index.items().filter(|item| shown(item).is_none()).count();
        Ok(Self {
            omitted: (index.omissions().len() + hidden) as u64,
            index,
            reads: cache.direct_reads().clone(),
            readers: FolderReaders::new(cache, READERS),
        })
    }

    fn has_children(&self, id: ItemId) -> bool {
        let shown = |&id: &ItemId| self.index.item(id).and_then(shown).is_some();
        self.index
            .children(id)
            .is_some_and(|children| children.iter().any(shown))
    }

    pub(super) fn omitted(&self) -> u64 {
        self.omitted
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
            let Some(size) = shown(item) else {
                continue;
            };
            rows.push(Entry {
                id: id.get() as u64,
                name: item.name().into(),
                size,
                modified: item.modified.utc_seconds,
                empty: size.is_none() && !self.has_children(id),
            });
        }
        Ok(rows)
    }

    fn read(&self, id: u64, offset: u64, length: u64, out: &dyn Transfer) -> io::Result<()> {
        let id = entry_id(id)?;
        let item = self
            .index
            .item(id)
            .filter(|e| !e.encrypted && e.kind == EntryKind::File)
            .ok_or_else(|| io::Error::from(io::ErrorKind::PermissionDenied))?;
        let entry = item
            .data_entry
            .ok_or_else(|| io::Error::other("Missing archive payload."))?;
        let end = offset
            .checked_add(length)
            .filter(|end| item.size.is_some_and(|size| *end <= size))
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let token = CancellationToken::from_shared_flag(out.canceled());
        // The reader can cancel and Explorer shows progress. Neither time
        // nor the distance to the file may end the read. Requests also
        // come from thumbnails, so keep the memory limit of such work.
        let limits = StreamLimits {
            decoder_memory: StreamLimits::default().decoder_memory,
            ..StreamLimits::user_started()
        };
        let checks = ArchiveLimits::default();
        // Windows may keep the bytes after this request. A positioned
        // read of a stored ZIP member only verifies a range, so serve it
        // from the same complete, checked stream as a compressed member.
        let mut progress = |at: FolderReadProgress<'_>| out.decoding(at.decoded, at.total);
        self.readers
            .read(&self.index, id, &limits, &token, &mut progress, |cache| {
                let mut at = offset;
                let mut chunk = Vec::with_capacity(TRANSFER_CHUNK);
                while at < end {
                    let size = (end - at).min(TRANSFER_CHUNK as u64) as usize;
                    chunk.clear();
                    while chunk.len() < size {
                        let part = cache
                            .read_at(
                                entry,
                                at + chunk.len() as u64,
                                size - chunk.len(),
                                &checks,
                                &token,
                            )
                            .map_err(io::Error::other)?
                            .filter(|part| !part.is_empty())
                            .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
                        chunk.extend_from_slice(&part);
                    }
                    out.send(&chunk)?;
                    at += size as u64;
                }
                if (offset, Some(length)) == (0, item.size) {
                    // Windows has the whole file now and keeps it.
                    cache.remove(entry);
                }
                Ok(())
            })
            .map_err(io::Error::other)?
    }
}
