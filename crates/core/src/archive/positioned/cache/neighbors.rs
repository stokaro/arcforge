//! Mount-only read-ahead. An explicit SDK request never opts into this.
//! Decide from the mounted index and provider boundaries, never the reader's PID.

use std::time::{Duration, Instant};

use super::{DecodedCache, check};
use crate::archive::folder_index::{FolderIndex, ItemId};
use crate::archive::{ArchiveError, CancellationToken, EntryId, EntryKind, StreamLimits};

const MAX_FILES: usize = 16;
const MAX_MEMBER: u64 = 512 * 1024;
const MAX_BATCH: u64 = 4 * 1024 * 1024;

impl DecodedCache {
    /// Prepare one mounted file on a cache miss. Opt in to retaining nearby
    /// small files in the same folder and compressed stream. A refused batch
    /// publishes no partial copy. Retry the requested file on its own
    /// within the remaining budget unless canceled or the source changed.
    pub fn prepare_folder_read(
        &mut self,
        index: &FolderIndex,
        item: ItemId,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        self.prepare_folder_read_with_progress(index, item, cancel, &mut |_| {})
    }

    pub(in crate::archive) fn prepare_folder_read_with_progress(
        &mut self,
        index: &FolderIndex,
        item: ItemId,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(crate::archive::StreamProgress),
    ) -> Result<(), ArchiveError> {
        let start = Instant::now();
        let mut single = StreamLimits::default();
        let deadline = single.deadline(start);
        check(cancel, deadline)?;
        if !self.listing.matches_folder(index) {
            return Err(ArchiveError::SourceChanged);
        }
        let item = index.item(item).ok_or(ArchiveError::SourceChanged)?;
        let entry = item
            .data_entry
            .ok_or_else(|| ArchiveError::Unsupported("this folder item has no file data".into()))?;
        // A hard link can name an item in another directory. Serve its
        // bytes, but never speculate in the target directory through a link.
        if !self.read_ahead || item.source != Some(entry) || self.slots.contains_key(&entry) {
            return self
                .prepare(&[entry], &single, cancel, progress)
                .map(|_| ());
        }
        let mut batch = StreamLimits {
            max_entries: MAX_FILES as u64,
            max_entry_bytes: MAX_MEMBER,
            max_total_bytes: single.max_total_bytes / 8,
            max_read_bytes: single.max_read_bytes / 8,
            operation_timeout: Duration::from_secs(30).min(single.operation_timeout),
            ..single.clone()
        };
        let entries = self.neighbors(index, entry, &batch, cancel)?;
        if entries.len() > 1 {
            batch.operation_timeout = batch.operation_timeout.saturating_sub(start.elapsed());
            match self.prepare_group(&entries, Some(entry), &batch, cancel, progress) {
                Ok(_) => return Ok(()),
                Err(error @ (ArchiveError::Cancelled | ArchiveError::SourceChanged)) => {
                    return Err(error);
                }
                Err(_) => {
                    // A damaged sibling or a full temporary volume must not
                    // poison the requested file. Leave the failed batch out
                    // for this mount. Charge its maximum cost before retrying.
                    self.read_ahead = false;
                    single.max_total_bytes -= batch.max_total_bytes;
                    single.max_read_bytes -= batch.max_read_bytes;
                }
            }
        }
        check(cancel, deadline)?;
        single.operation_timeout = single.operation_timeout.saturating_sub(start.elapsed());
        self.prepare(&[entry], &single, cancel, progress)
            .map(|_| ())
    }

    fn neighbors(
        &self,
        index: &FolderIndex,
        entry: EntryId,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<Vec<EntryId>, ArchiveError> {
        let Some((parent, mut total)) = self.sibling(index, entry) else {
            return Ok(Vec::new());
        };
        let (files, bytes) = self.read_ahead_room(total, cancel)?;
        let mut entries = Vec::new();
        // Look forward first for sequential copies, then reuse the prefix
        // the decoder traverses anyway. Stop at the first gap in either direction.
        for step in [1, -1] {
            let mut last = entry;
            while entries.len() + 1 < files {
                cancel.check()?;
                let Some(next) = last.checked_add_signed(step) else {
                    break;
                };
                let Some((folder, size)) = self.sibling(index, next) else {
                    break;
                };
                if folder != parent
                    || total + size > bytes
                    || self.slots.contains_key(&next)
                    || !self.reads.session.share_folder_decode(
                        last.min(next),
                        last.max(next),
                        limits,
                    )
                {
                    break;
                }
                total += size;
                entries.push(next);
                last = next;
            }
        }
        // The stream reads in source order. The caller's file is most recent.
        entries.push(entry);
        Ok(entries)
    }

    // Walk the same eviction order as prepare_group. Make room for a
    // real read, but never evict another client hit just for read-ahead.
    fn read_ahead_room(
        &self,
        requested: u64,
        cancel: &CancellationToken,
    ) -> Result<(usize, u64), ArchiveError> {
        let mut files = self.limits.max_files - self.slots.len();
        let mut bytes = self.limits.max_bytes - self.bytes;
        for &(age, id) in &self.order {
            if (age != 0 && files > 0 && bytes >= requested)
                || (files >= MAX_FILES && bytes >= MAX_BATCH)
            {
                break;
            }
            cancel.check()?;
            files += 1;
            bytes += self.slots[&id].member.size();
        }
        Ok((files.min(MAX_FILES), bytes.min(MAX_BATCH)))
    }

    fn sibling(&self, index: &FolderIndex, entry: EntryId) -> Option<(ItemId, u64)> {
        let item = index.item(index.for_entry(entry)?)?;
        let size = item.size?;
        if item.kind != EntryKind::File
            || item.source != Some(entry)
            || item.data_entry != Some(entry)
            || item.encrypted
            || !(1..=MAX_MEMBER).contains(&size)
        {
            return None;
        }
        Some((item.parent?, size))
    }
}
