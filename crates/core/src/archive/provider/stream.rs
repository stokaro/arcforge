use std::io::{ErrorKind, Read, Write};
use std::time::{Duration, Instant};

use zip::ZipReadOptions;

use super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, DownloadMark, EntryId, EntryKind, EntryStream,
    FilenamePolicy, StreamLimits, StreamProgress, StreamTotals, StreamedEntry,
};
use super::io::BudgetReader;
use super::{
    ProviderRecord, SourceState, check_source_identity, encrypted, entry_kind, open_source_reader,
    pin_data_start, supports_codec, validate_descriptor, validate_local, validate_policy,
    verify_source,
};

const OUTPUT_CHUNK: usize = 16 * 1024;

/// One extraction operation's source cursor, cumulative budgets and validation.
///
/// Sinks may contain partial data after an error. The caller owns file creation,
/// placement, flushing and partial-output reporting. A successful `copy_entry`
/// validates that entry; `finish` is required to validate the complete source
/// metadata again before the caller reports operation success.
#[derive(Debug)]
pub(super) struct ZipStream<'a> {
    source: &'a SourceState,
    policy: &'a FilenamePolicy,
    reader: BudgetReader,
    limits: StreamLimits,
    cancel: CancellationToken,
    started: Instant,
    entries: u64,
    bytes_written: u64,
    failure: Option<ArchiveError>,
}

pub(super) fn begin_zip_stream<'a>(
    source: &'a SourceState,
    policy: &'a FilenamePolicy,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<ZipStream<'a>, ArchiveError> {
    let started = Instant::now();
    check_control(cancel, started, limits.operation_timeout)?;
    validate_policy(policy, Some(source.records.len() as u64))?;
    let read_limits = ArchiveLimits {
        max_read_bytes: limits.max_read_bytes,
        operation_timeout: limits.operation_timeout,
        ..ArchiveLimits::user_started()
    };
    let mut reader = open_source_reader(source, &read_limits, cancel)?;
    verify_source(&mut reader, source)?;
    check_control(cancel, started, limits.operation_timeout)?;
    Ok(ZipStream {
        source,
        policy,
        reader,
        limits: limits.clone(),
        cancel: cancel.clone(),
        started,
        entries: 0,
        bytes_written: 0,
        failure: None,
    })
}

impl ZipStream<'_> {
    /// Validate the selected original headers before a caller creates output.
    /// Names were already reconciled in the immutable snapshot; this cannot
    /// discover a different path after destination placement starts.
    pub(in crate::archive) fn preflight_entries(
        &mut self,
        entries: impl IntoIterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        let result = self.preflight_entries_inner(entries);
        if let Err(error) = &result {
            self.failure = Some(error.clone());
        }
        result
    }

    fn preflight_entries_inner(
        &mut self,
        entries: impl IntoIterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        let source = self.source;
        for (count, entry_id) in entries.into_iter().enumerate() {
            self.check()?;
            if count as u64 >= self.limits.max_entries {
                return Err(ArchiveError::LimitExceeded("preflight entry count".into()));
            }
            let record = usize::try_from(entry_id)
                .ok()
                .and_then(|index| source.records.get(index))
                .ok_or(ArchiveError::EntryNotFound(entry_id))?;
            // Extraction reads a selected link's target with `verify_entry`.
            check_streamable(record, true)?;
            let local = validate_local(
                &mut self.reader,
                record,
                source.footer.directory_offset,
                Some(self.policy.choice_for(entry_id)),
            )?;
            if record.raw.flags() & 8 != 0 {
                validate_descriptor(
                    &mut self.reader,
                    record,
                    local.data_end,
                    source.footer.directory_offset,
                )?;
            }
            pin_data_start(record, local.data_start)?;
        }
        check_source_identity(
            &self.reader,
            &source.path,
            source.identity.as_ref(),
            &source.stamp,
        )?;
        self.check()
    }

    /// Copy a complete regular file, or verify an empty directory with a sink.
    /// Every error poisons the session. No later call can report success after a
    /// failed CRC, cancellation, source conflict or sink write, unless a test
    /// clears an entry's own damage with `resume_after_entry_error`;
    /// extraction never does.
    pub fn copy_entry(
        &mut self,
        entry_id: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        let result = self.copy_entry_inner(entry_id, sink, progress, false);
        if let Err(error) = &result {
            self.failure = Some(error.clone());
        }
        result
    }

    /// Read an entry, or a link's target, to its end to check it. Errors
    /// poison the session as in `copy_entry`.
    pub fn verify_entry(
        &mut self,
        entry_id: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        let result = self.copy_entry_inner(entry_id, sink, progress, true);
        if let Err(error) = &result {
            self.failure = Some(error.clone());
        }
        result
    }

    /// Clear a failure that concerned only the failed entry's own data.
    /// The next entry seeks to its own header, which is validated again
    /// with the source identity before its data is read.
    pub fn resume_after_entry_error(&mut self) -> bool {
        match &self.failure {
            None => true,
            Some(ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_)) => {
                let failure = self.failure.take();
                if self.check().is_ok() {
                    true
                } else {
                    self.failure = failure;
                    false
                }
            }
            Some(_) => false,
        }
    }

    /// Observed work, including bytes accepted by a sink before an error.
    pub fn totals(&self) -> StreamTotals {
        StreamTotals {
            entries: self.entries,
            bytes_written: self.bytes_written,
            bytes_read: self.reader.bytes_read(),
            bytes_discarded: 0,
        }
    }

    /// Recheck the actual source's metadata fingerprint before reporting success.
    /// This does not flush sinks or publish destination paths.
    pub fn finish(mut self) -> Result<StreamTotals, ArchiveError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        self.check()?;
        verify_source(&mut self.reader, self.source)?;
        self.check()?;
        Ok(self.totals())
    }

    fn check(&self) -> Result<(), ArchiveError> {
        check_control(&self.cancel, self.started, self.limits.operation_timeout)?;
        self.reader.check()
    }

    fn copy_entry_inner(
        &mut self,
        entry_id: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
        links: bool,
    ) -> Result<StreamedEntry, ArchiveError> {
        self.check()?;
        let source = self.source;
        let record = source.record(entry_id)?;
        let raw = &record.raw;
        check_streamable(record, links)?;
        if self.entries >= self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("streamed entry count".into()));
        }
        if raw.size > self.limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded(
                "per-entry streamed output bytes".into(),
            ));
        }
        let expected_total = self
            .bytes_written
            .checked_add(raw.size)
            .ok_or_else(|| ArchiveError::LimitExceeded("streamed output total overflow".into()))?;
        if expected_total > self.limits.max_total_bytes {
            return Err(ArchiveError::LimitExceeded(
                "cumulative streamed output bytes".into(),
            ));
        }
        check_source_identity(
            &self.reader,
            &source.path,
            source.identity.as_ref(),
            &source.stamp,
        )?;
        let choice = self.policy.choice_for(entry_id);
        let local = validate_local(
            &mut self.reader,
            record,
            source.footer.directory_offset,
            Some(choice),
        )?;
        pin_data_start(record, local.data_start)?;
        let mut entry_bytes_written = 0_u64;
        progress(StreamProgress {
            entry_id,
            bytes_discarded: 0,
            entry_bytes_written,
            total_bytes_written: self.bytes_written,
            entry_size: raw.size,
        });
        {
            // Borrowed metadata prevents ZipFile::Drop from draining a failed or
            // cancelled entry's remaining input.
            let mut file = record
                .metadata
                .as_ref()
                .with_reader(&mut self.reader, ZipReadOptions::new())?;
            let mut chunk = [0; OUTPUT_CHUNK];
            loop {
                check_control(&self.cancel, self.started, self.limits.operation_timeout)?;
                let remaining = raw
                    .size
                    .saturating_sub(entry_bytes_written)
                    .min(
                        self.limits
                            .max_entry_bytes
                            .saturating_sub(entry_bytes_written),
                    )
                    .min(
                        self.limits
                            .max_total_bytes
                            .saturating_sub(self.bytes_written),
                    );
                // One byte of lookahead distinguishes EOF from excess output;
                // that byte is never written if any declared or actual limit fails.
                let requested = remaining.saturating_add(1).min(OUTPUT_CHUNK as u64) as usize;
                let count = file
                    .read(&mut chunk[..requested])
                    .map_err(super::payload_read_error)?;
                if count == 0 {
                    break; // Complete read through the dependency's CRC check.
                }
                let entry_end = entry_bytes_written
                    .checked_add(count as u64)
                    .ok_or_else(|| ArchiveError::LimitExceeded("entry output overflow".into()))?;
                let total_end = self
                    .bytes_written
                    .checked_add(count as u64)
                    .ok_or_else(|| {
                        ArchiveError::LimitExceeded("streamed output total overflow".into())
                    })?;
                if entry_end > raw.size {
                    return Err(ArchiveError::InvalidArchive(
                        "streamed output exceeds the declared entry size".into(),
                    ));
                }
                if entry_end > self.limits.max_entry_bytes
                    || total_end > self.limits.max_total_bytes
                {
                    return Err(ArchiveError::LimitExceeded(
                        "actual streamed output bytes".into(),
                    ));
                }
                let mut pending = &chunk[..count];
                while !pending.is_empty() {
                    check_control(&self.cancel, self.started, self.limits.operation_timeout)?;
                    let written = match sink.write(pending) {
                        Ok(0) => {
                            return Err(ArchiveError::Io(
                                "destination write returned zero before the entry completed".into(),
                            ));
                        }
                        Ok(written) if written <= pending.len() => written,
                        Ok(_) => {
                            return Err(ArchiveError::Io(
                                "destination writer reported more bytes than supplied".into(),
                            ));
                        }
                        Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                        Err(error) => {
                            // A sink can stop with a typed reason, such as
                            // the destination running low on free space.
                            if let Some(typed) = error
                                .get_ref()
                                .and_then(|inner| inner.downcast_ref::<ArchiveError>())
                            {
                                return Err(typed.clone());
                            }
                            return Err(ArchiveError::Io(format!(
                                "destination write failed: {error}"
                            )));
                        }
                    };
                    entry_bytes_written += written as u64;
                    self.bytes_written += written as u64;
                    pending = &pending[written..];
                    progress(StreamProgress {
                        entry_id,
                        bytes_discarded: 0,
                        entry_bytes_written,
                        total_bytes_written: self.bytes_written,
                        entry_size: raw.size,
                    });
                }
            }
        }
        if entry_bytes_written != raw.size {
            return Err(ArchiveError::InvalidArchive(
                "streamed output is shorter than the declared entry size".into(),
            ));
        }
        if raw.flags() & 8 != 0 {
            validate_descriptor(
                &mut self.reader,
                record,
                local.data_end,
                source.footer.directory_offset,
            )?;
        }
        let after = validate_local(
            &mut self.reader,
            record,
            source.footer.directory_offset,
            Some(choice),
        )?;
        if after != local {
            return Err(ArchiveError::SourceChanged);
        }
        check_source_identity(
            &self.reader,
            &source.path,
            source.identity.as_ref(),
            &source.stamp,
        )?;
        self.check()?;
        self.entries += 1; // max_entries was checked before work; this cannot overflow.
        Ok(StreamedEntry {
            entry_id,
            bytes_written: entry_bytes_written,
            crc32_verified: true,
        })
    }
}

impl EntryStream for ZipStream<'_> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        ZipStream::preflight_entries(self, entries)
    }

    fn copy_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.copy_entry(entry, sink, progress)
    }

    fn verify_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.verify_entry(entry, sink, progress)
    }

    fn resume_after_entry_error(&mut self) -> bool {
        self.resume_after_entry_error()
    }

    fn totals(&self) -> StreamTotals {
        self.totals()
    }

    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        // A split ZIP's mark is its selected file's. Bytes a preview host
        // lent have no file, and no mark ArcForge could read.
        let file = match (self.reader.file(), &self.source.identity) {
            (Some(file), _) => file,
            (None, Some(identity)) => identity.as_file(),
            (None, None) => return Ok(None),
        };
        Ok(DownloadMark::read(file, &self.source.path)?)
    }

    fn finish(self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        (*self).finish()
    }
}

/// Whether a stream can read the entry: a file, an empty directory, or,
/// for a test with `links`, a symbolic link's target.
pub(super) fn check_streamable(record: &ProviderRecord, links: bool) -> Result<(), ArchiveError> {
    let raw = &record.raw;
    match entry_kind(record) {
        EntryKind::File => {}
        EntryKind::Symlink if links => {}
        EntryKind::Directory if raw.size == 0 => {}
        EntryKind::Directory => {
            return Err(ArchiveError::Unsupported(
                "directory entries containing file data cannot be streamed".into(),
            ));
        }
        EntryKind::Symlink | EntryKind::Special => {
            return Err(ArchiveError::Unsupported(
                "symbolic links, special files and conflicting entry types cannot be streamed"
                    .into(),
            ));
        }
    }
    if encrypted(record) {
        return Err(ArchiveError::Unsupported(
            "encrypted entries cannot be streamed".into(),
        ));
    }
    if !supports_codec(raw.method()) {
        return Err(ArchiveError::Unsupported(format!(
            "streaming supports Stored (0) and Deflate (8), entry uses method {}",
            raw.method()
        )));
    }
    Ok(())
}

fn check_control(
    cancel: &CancellationToken,
    started: Instant,
    timeout: Duration,
) -> Result<(), ArchiveError> {
    cancel.check()?;
    if started.elapsed() >= timeout {
        return Err(ArchiveError::LimitExceeded(
            "streaming session time budget".into(),
        ));
    }
    Ok(())
}
