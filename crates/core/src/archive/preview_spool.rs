//! Checked materialization for a seekable preview of a sequential entry.

use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use super::preview_range::RangeReader;
use super::source::{
    HostFile, ReadSource, SourceCursor, SourceLayer, Spool, SpoolWriter, TraversalBudget,
    TraversalLimits,
};
use super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryAccess, EntryId,
    EntryKind, EntryPreviewRange, OpenPhase, OpenProgress, OpenProgressSink, PreviewRangeIntegrity,
    StreamLimits, begin_stream,
};

impl ArchiveSnapshot {
    /// Whether a selected file can be prepared into private scratch space.
    /// The answer uses retained metadata only.
    pub fn supports_spooled_preview(&self, entry: EntryId) -> bool {
        // Keep the existing RAR preview path. This preparation relies on
        // the checked entry stream of the other archive providers.
        #[cfg(not(arcforge_variant = "unpacker-free"))]
        if self.capabilities().format.id == super::rar::RAR_FORMAT {
            return false;
        }
        let Some(member) = self.entry(entry) else {
            return false;
        };
        member.kind == EntryKind::File
            && !member.encrypted
            && !self.inside_encrypted_layer()
            && !(self.capabilities().format.encrypted_headers && self.names_encrypted())
            && !self.is_lent()
            && self.check_entry(EntryAccess::Preview, entry).is_ok()
            && self.check_entry(EntryAccess::Extract, entry).is_ok()
    }
}

/// Prepare a checked private copy of one entry for a seekable preview.
/// The first page is available only after the stream has completed its
/// source and payload checks. Each following page reads the private copy.
pub fn prepare_entry_preview_range(
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<EntryPreviewRange, ArchiveError> {
    cancel.check()?;
    snapshot.check_entry(EntryAccess::Preview, entry)?;
    snapshot.check_entry(EntryAccess::Extract, entry)?;
    if !snapshot.supports_spooled_preview(entry) {
        return Err(ArchiveError::Unsupported(
            "this entry cannot be prepared in a private preview file".into(),
        ));
    }
    let member = snapshot
        .entry(entry)
        .ok_or(ArchiveError::EntryNotFound(entry))?;
    let backing: Arc<dyn ReadSource> = match &snapshot.origin {
        Some(origin) => Arc::clone(&origin.source),
        None => Arc::new(HostFile::open_selected(snapshot.path())?),
    };
    backing.check_unchanged()?;

    let maximum = limits.max_entry_bytes.min(limits.max_total_bytes);
    let budget = TraversalBudget::new(
        TraversalLimits {
            max_read_bytes: limits.max_read_bytes,
            max_decoded_bytes: maximum,
            max_temp_bytes: maximum,
            time_limit: limits.operation_timeout,
            ..TraversalLimits::default()
        },
        cancel,
    );
    let stream_limits = StreamLimits {
        max_entries: limits.max_entries.min(1),
        ..budget.stream_limits(maximum, limits.decoder_memory)
    };
    let mut stream = begin_stream(snapshot, &stream_limits, cancel)?;
    stream.preflight_entries(&mut std::iter::once(entry))?;
    let size = member.recorded_size();
    let mut writer = SpoolWriter::create(&budget, "preview", size, maximum)?;
    let mut copying = |sample: super::StreamProgress| {
        progress.report(
            OpenProgress::bytes(OpenPhase::Copying, sample.entry_bytes_written, size)
                .decoded(sample.bytes_discarded, None),
        );
    };
    let checked = stream.copy_entry(entry, &mut writer, &mut copying)?;
    let totals = stream.finish()?;
    budget.charge_read(totals.bytes_read)?;
    backing.check_unchanged()?;
    if checked.bytes_written != writer.written() {
        return Err(ArchiveError::InvalidArchive(
            "private preview length disagrees with the entry stream".into(),
        ));
    }

    let identity = backing.identity().with(SourceLayer::Entry {
        snapshot: snapshot.id.clone(),
        metadata_revision: snapshot.metadata_revision.clone(),
        entry_id: entry,
        name: member.name.display.clone(),
        provider: snapshot.capabilities().provider.clone(),
        format: snapshot.capabilities().format.id.clone(),
    });
    let spool = writer.finish(identity, Some(backing))?;
    let bytes = spool.len();
    let integrity = if checked.crc32_verified {
        PreviewRangeIntegrity::Verified
    } else {
        PreviewRangeIntegrity::CompleteUnverified
    };
    progress.finish(
        OpenProgress::bytes(OpenPhase::Copying, bytes, Some(bytes))
            .decoded(totals.bytes_discarded, None),
    );
    cancel.check()?;
    Ok(
        EntryPreviewRange::new(entry, bytes, SpoolRange(Arc::new(spool)))
            .with_origin(snapshot.origin.clone())
            .with_integrity(integrity),
    )
}

#[derive(Debug)]
struct SpoolRange(Arc<Spool>);

impl RangeReader for SpoolRange {
    fn read_at(
        &self,
        offset: u64,
        bytes: &mut [u8],
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let budget = TraversalBudget::new(
            TraversalLimits {
                max_read_bytes: limits.max_read_bytes,
                time_limit: limits.operation_timeout,
                ..TraversalLimits::default()
            },
            cancel,
        );
        budget.check()?;
        self.0.check_unchanged()?;
        if !bytes.is_empty() {
            if bytes.len() as u64 > limits.max_read_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "preview page read bytes".into(),
                ));
            }
            let source: Arc<dyn ReadSource> = self.0.clone();
            let mut reader = SourceCursor::new(source, &budget);
            reader.seek(SeekFrom::Start(offset))?;
            reader.read_exact(bytes)?;
            self.0.check_unchanged()?;
        }
        budget.check()
    }
}
