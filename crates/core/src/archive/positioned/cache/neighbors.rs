//! Mount-only read-ahead. An explicit SDK request never opts into this.
//! Decide from the mounted index and provider boundaries, never the reader's PID.

use std::time::{Duration, Instant};

use super::{DecodedCache, Outlet, check};
use crate::archive::folder_index::{FolderIndex, ItemId};
use crate::archive::{
    ArchiveError, CancellationToken, EntryId, EntryKind, StreamLimits, StreamProgress,
};

const MAX_FILES: usize = 16;
const MAX_FORWARD_MEMBER: u64 = 512 * 1024;
// Reaching the request already requires decoding the prefix. Bound
// the number of listing lookups even on streams with millions of entries.
const PREFIX_LOOKUPS: usize = 64;
pub(super) const MAX_BATCH: u64 = 4 * 1024 * 1024;

/// How much of the data that a folder read has to decode is done. The
/// total includes what comes before the file in its compressed stream.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FolderReadProgress<'a> {
    /// The files that this attempt will add to the cache.
    pub entries: &'a [EntryId],
    pub decoded: u64,
    pub total: u64,
}

type ProgressSink<'a> = &'a mut dyn FnMut(FolderReadProgress<'_>);

impl DecodedCache {
    /// Prepare one mounted file on a cache miss. Keep a short run of small
    /// files ahead and reuse the prefix of this same compressed stream.
    /// A refused batch publishes no partial copy. Retry the requested file
    /// on its own within the remaining budget unless canceled or the
    /// source changed.
    pub fn prepare_folder_read(
        &mut self,
        index: &FolderIndex,
        item: ItemId,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        self.prepare_folder_read_with(index, item, &StreamLimits::default(), cancel, &mut |_| {})
    }

    /// The same for a caller that shows progress and can cancel, and so
    /// chooses its own limits for reaching a file late in a large stream.
    /// The first report of an attempt comes before any decoding. A copy
    /// that is already there causes no report.
    pub fn prepare_folder_read_with(
        &mut self,
        index: &FolderIndex,
        item: ItemId,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        progress: ProgressSink<'_>,
    ) -> Result<(), ArchiveError> {
        self.folder_read(index, item, None, limits, cancel, progress)
    }

    /// Decode a file that has no copy straight into `sink`. The bytes come
    /// before their checksum is known, and only success vouches for them.
    /// Small neighbors get copies as they do for a prepared file.
    pub(super) fn stream_folder_read(
        &mut self,
        index: &FolderIndex,
        item: ItemId,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        progress: ProgressSink<'_>,
        outlet: &mut Outlet<'_>,
    ) -> Result<(), ArchiveError> {
        self.folder_read(index, item, Some(outlet), limits, cancel, progress)
    }

    fn folder_read(
        &mut self,
        index: &FolderIndex,
        item: ItemId,
        mut outlet: Option<&mut Outlet<'_>>,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        progress: ProgressSink<'_>,
    ) -> Result<(), ArchiveError> {
        let start = Instant::now();
        let mut single = limits.clone();
        let deadline = single.deadline(start);
        check(cancel, deadline)?;
        if !self.listing.matches_folder(index) {
            return Err(ArchiveError::SourceChanged);
        }
        let item = index.item(item).ok_or(ArchiveError::SourceChanged)?;
        let entry = item
            .data_entry
            .ok_or_else(|| ArchiveError::Unsupported("this folder item has no file data".into()))?;
        let mut spent = 0;
        // A hard link can name an item in another directory. Serve its
        // bytes, but never speculate in the target directory through a link.
        if self.read_ahead && item.source == Some(entry) && !self.slots.contains_key(&entry) {
            let mut batch = StreamLimits {
                max_entries: MAX_FILES as u64,
                max_entry_bytes: MAX_BATCH,
                max_total_bytes: single.max_total_bytes / 8,
                max_read_bytes: single.max_read_bytes / 8,
                // Without a time limit, giving up on the batch would only
                // decode the same data from the start again.
                operation_timeout: if single.operation_timeout == Duration::MAX {
                    Duration::MAX
                } else {
                    Duration::from_secs(30).min(single.operation_timeout)
                },
                ..single.clone()
            };
            let entries = self.neighbors(index, entry, &batch, cancel)?;
            if entries.len() > 1 {
                batch = batch.remaining(start);
                let out = outlet.as_deref_mut();
                match self.prepare_step(&entries, entry, out, &batch, cancel, &mut spent, progress)
                {
                    Ok(()) => return Ok(()),
                    Err(error @ (ArchiveError::Cancelled | ArchiveError::SourceChanged)) => {
                        return Err(error);
                    }
                    Err(error) if outlet.as_ref().is_some_and(|outlet| outlet.closed) => {
                        return Err(error);
                    }
                    Err(error) => {
                        // A damaged sibling or a full temporary volume must not
                        // poison the requested file. Charge the maximum cost of
                        // the failed batch before retrying. A full volume can
                        // have room again later, but damage stays.
                        self.read_ahead = matches!(error, ArchiveError::SpoolSpace { .. });
                        if let Some(outlet) = outlet.as_deref_mut() {
                            outlet.restart();
                        }
                        single.max_total_bytes -= batch.max_total_bytes;
                        single.max_read_bytes -= batch.max_read_bytes;
                    }
                }
            }
            check(cancel, deadline)?;
            single = single.remaining(start);
        }
        self.prepare_step(
            &[entry],
            entry,
            outlet,
            &single,
            cancel,
            &mut spent,
            progress,
        )
    }

    /// Decode one group of a stream. `spent` counts what earlier attempts
    /// decoded in vain, so that progress never claims that work was free.
    #[allow(clippy::too_many_arguments)]
    fn prepare_step(
        &mut self,
        entries: &[EntryId],
        requested: EntryId,
        outlet: Option<&mut Outlet<'_>>,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        spent: &mut u64,
        progress: ProgressSink<'_>,
    ) -> Result<(), ArchiveError> {
        // The group decodes from where its first file can start. A later one
        // can have a place of its own, and then it counts from there.
        let (mut first, mut size, mut end) = (u64::MAX, 0_u64, 0);
        for &id in entries {
            let before = self.reads.session.decoded_before(id);
            let member = self.member_size(id)?;
            first = first.min(before);
            size = size.saturating_add(member);
            end = end.max(before.saturating_add(member));
        }
        let end = end.max(first.saturating_add(size));
        let before = *spent;
        let total = before.saturating_add(end);
        let through = outlet.as_ref().map(|outlet| outlet.entry);
        let copies: Vec<_> = entries
            .iter()
            .copied()
            .filter(|id| through != Some(*id))
            .collect();
        let mut report = |decoded| {
            progress(FolderReadProgress {
                entries: &copies,
                decoded,
                total,
            });
        };
        if entries.iter().any(|id| !self.slots.contains_key(id)) {
            report(before);
        }
        let mut count = |at: StreamProgress| {
            let decoded = at.bytes_discarded.saturating_add(at.total_bytes_written);
            *spent = before.saturating_add(decoded);
            report((*spent).min(total));
        };
        self.prepare_group(entries, Some(requested), outlet, limits, cancel, &mut count)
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
        if total >= MAX_BATCH {
            return Ok(Vec::new());
        }
        let (files, bytes) = self.read_ahead_room(total, cancel)?;
        let mut entries = Vec::new();
        // Do not extend the decode past a large file. In the prefix we
        // already have to decode, walk past a cache hit or a file that
        // won't fit, but never across a change of folder or stream.
        for (step, lookups) in [(1, MAX_FILES - 1), (-1, PREFIX_LOOKUPS)] {
            if step == 1 && total > MAX_FORWARD_MEMBER {
                continue;
            }
            let mut last = entry;
            for _ in 0..lookups {
                if entries.len() + 1 >= files || total >= bytes {
                    break;
                }
                cancel.check()?;
                let Some(next) = last.checked_add_signed(step) else {
                    break;
                };
                let Some((folder, size)) = self.sibling(index, next) else {
                    break;
                };
                if folder != parent
                    || !self.reads.session.share_folder_decode(
                        last.min(next),
                        last.max(next),
                        limits,
                    )
                {
                    break;
                }
                last = next;
                let ready = self.slots.contains_key(&next) || self.elsewhere.contains(&next);
                if ready || size > bytes - total {
                    if step == 1 {
                        break;
                    }
                    continue;
                }
                if step == 1 && size > MAX_FORWARD_MEMBER {
                    break;
                }
                total += size;
                entries.push(next);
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
            || size == 0
        {
            return None;
        }
        Some((item.parent?, size))
    }
}
