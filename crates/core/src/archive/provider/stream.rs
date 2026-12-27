use std::io::{ErrorKind, Write};
use std::time::{Duration, Instant};

use super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, DownloadMark, EntryId, EntryKind, EntryStream,
    FilenamePolicy, StreamLimits, StreamProgress, StreamTotals, StreamedEntry,
};
use super::io::BudgetReader;
use super::{
    ProviderRecord, SourceState, check_session_handle, entry_kind, open_source_reader,
    validate_descriptor, validate_local, validate_local_place, validate_policy, verify_source,
};

mod deflate;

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
    ahead: std::cell::OnceCell<Option<deflate::Ahead>>,
    check_source: fn(&mut BudgetReader, &SourceState) -> Result<(), ArchiveError>,
}

pub(super) fn begin_zip_stream<'a>(
    source: &'a SourceState,
    policy: &'a FilenamePolicy,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<ZipStream<'a>, ArchiveError> {
    begin_with(source, policy, limits, cancel, verify_source)
}

pub(super) fn from_session<'a>(
    source: &'a SourceState,
    reads: &'a super::super::PositionedReads,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<ZipStream<'a>, ArchiveError> {
    begin_with(
        source,
        reads.policy_for(source)?,
        limits,
        cancel,
        super::check_session_source,
    )
}

fn begin_with<'a>(
    source: &'a SourceState,
    policy: &'a FilenamePolicy,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    check_source: fn(&mut BudgetReader, &SourceState) -> Result<(), ArchiveError>,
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
    check_source(&mut reader, source)?;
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
        ahead: std::cell::OnceCell::new(),
        check_source,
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
            source.check_password_given(record, entry_id)?;
            validate_local_place(
                &mut self.reader,
                record,
                source.footer.directory_offset,
                Some(self.policy.choice_for(entry_id)),
            )?;
            // What the local header and the data descriptor say about the
            // data concerns one entry. Its read checks them, and fails alone.
        }
        check_session_handle(&mut self.reader, source)?;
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
            Some(
                ArchiveError::InvalidArchive(_)
                | ArchiveError::Unsupported(_)
                | ArchiveError::PasswordRequired { .. }
                | ArchiveError::WrongPassword { .. },
            ) => {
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

    /// Recheck the source under the same policy as at stream creation.
    /// This does not flush sinks or publish destination paths.
    pub fn finish(mut self) -> Result<StreamTotals, ArchiveError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        self.check()?;
        (self.check_source)(&mut self.reader, self.source)?;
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
        source.check_password_given(record, entry_id)?;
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
        // A small entry's local header, data and data descriptor come in
        // one read. The header is read from the file again after the data.
        let descriptor = if raw.flags() & 8 != 0 { 24 } else { 0 };
        let end = record
            .local
            .data_end
            .saturating_add(descriptor)
            .min(source.footer.directory_offset);
        let length = end.saturating_sub(raw.local_offset);
        check_entry_source(&mut self.reader, source, raw.local_offset, length)?;
        self.reader.prefetch(raw.local_offset, length)?;
        let choice = self.policy.choice_for(entry_id);
        let local = validate_local(
            &mut self.reader,
            record,
            source.footer.directory_offset,
            Some(choice),
        )?;
        let ready = self
            .ahead
            .get_mut()
            .and_then(Option::as_mut)
            .and_then(|worker| {
                let current = self
                    .reader
                    .prefetched(record.local.data_start, raw.compressed_size);
                worker.ready(entry_id, current)
            });
        let mut entry_bytes_written = 0_u64;
        progress(StreamProgress {
            entry_id,
            bytes_discarded: 0,
            entry_bytes_written,
            total_bytes_written: self.bytes_written,
            entry_size: raw.size,
        });
        let memory = self.limits.decoder_memory;
        let Self {
            reader,
            cancel,
            started,
            limits,
            bytes_written,
            ..
        } = self;
        // The declared size fits the limits, and the payload reader passes
        // on no more than it.
        let mut write = |chunk: &[u8]| {
            let mut pending = chunk;
            while !pending.is_empty() {
                check_control(cancel, *started, limits.operation_timeout)?;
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
                *bytes_written += written as u64;
                pending = &pending[written..];
                progress(StreamProgress {
                    entry_id,
                    bytes_discarded: 0,
                    entry_bytes_written,
                    total_bytes_written: *bytes_written,
                    entry_size: raw.size,
                });
            }
            check_control(cancel, *started, limits.operation_timeout)
        };
        if let Some(bytes) = ready {
            for part in bytes.chunks(super::payload::CHUNK) {
                write(part)?;
            }
        } else {
            source.read_entry(reader, record, entry_id, memory, cancel, &mut write)?;
        }
        if raw.flags() & 8 != 0 {
            validate_descriptor(
                &mut self.reader,
                record,
                local.data_end,
                source.footer.directory_offset,
            )?;
        }
        self.reader.forget_prefetched();
        let after = validate_local(
            &mut self.reader,
            record,
            source.footer.directory_offset,
            Some(choice),
        )?;
        if after != local {
            return Err(ArchiveError::SourceChanged);
        }
        check_entry_source(&mut self.reader, source, raw.local_offset, length)?;
        self.check()?;
        self.entries += 1; // max_entries was checked before work; this cannot overflow.
        Ok(StreamedEntry {
            entry_id,
            bytes_written: entry_bytes_written,
            crc32_verified: true,
        })
    }
}

/// Check that the files that hold an entry's `length` bytes from `offset`
/// are unchanged.
fn check_entry_source(
    reader: &mut BudgetReader,
    source: &SourceState,
    offset: u64,
    length: u64,
) -> Result<(), ArchiveError> {
    let Some(set) = &source.set else {
        return check_session_handle(reader, source);
    };
    reader.forget_prefetched();
    reader.check()?;
    set.check_unchanged_in(offset, length)
}

impl EntryStream for ZipStream<'_> {
    fn prepare_entry(&mut self, id: EntryId) {
        if self.failure.is_some()
            || self.check().is_err()
            || self.limits.max_read_bytes != u64::MAX
            || self.limits.max_entry_bytes != u64::MAX
            || self.limits.max_total_bytes != u64::MAX
            || self.limits.max_entries != u64::MAX
            || self.limits.operation_timeout != Duration::MAX
            || self.limits.decoder_memory != super::super::DecoderMemory::Available
            || self.reader.file().is_none()
        {
            return;
        }
        let Ok(record) = self.source.record(id) else {
            return;
        };
        if deflate::Ahead::eligible(record) {
            self.ahead
                .get_or_init(|| deflate::Ahead::start(&self.cancel));
            if let Some(Some(worker)) = self.ahead.get_mut() {
                worker.submit(id, record, &mut self.reader);
            }
        }
    }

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
    super::check_readable(record)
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
