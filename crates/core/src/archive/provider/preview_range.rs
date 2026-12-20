//! Direct views of checked plain Stored entries.

use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use super::super::preview_range::RangeReader;
use super::super::source::SourceWindow;
use super::{
    ArchiveError, ArchiveLimits, CancellationToken, EntryId, EntryKind, FilenamePolicy,
    SourceState, check_session_source, encrypted, entry_kind, open_source_reader, pin_data_start,
    representation::UTF8_FLAG, validate_descriptor, validate_local, verify_source,
};

const DESCRIPTOR_FLAG: u16 = 1 << 3;

#[derive(Debug)]
pub(super) struct StoredZipRange {
    source: Arc<SourceState>,
    payload: SourceWindow,
}

impl StoredZipRange {
    pub(super) fn supports(source: &SourceState, entry: EntryId) -> bool {
        source.record(entry).is_ok_and(|record| {
            entry_kind(record) == EntryKind::File
                && !encrypted(record)
                && record.method() == 0
                && record.raw.flags() & !(UTF8_FLAG | DESCRIPTOR_FLAG) == 0
        })
    }

    pub(super) fn open(
        source: Arc<SourceState>,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<(Self, u64)>, ArchiveError> {
        if Self::supports(&source, entry) && !source.recheck_within(limits) {
            return Err(ArchiveError::LimitExceeded(
                "snapshot exceeds operation metadata limits".into(),
            ));
        }
        Self::open_with(source, entry, policy, limits, cancel, verify_source)
    }

    /// The positioned session has already checked all metadata. Recheck
    /// identity and the selected local header and descriptor for each file.
    pub(super) fn from_session(
        source: Arc<SourceState>,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<Self>, ArchiveError> {
        Ok(
            Self::open_with(source, entry, policy, limits, cancel, check_session_source)?
                .map(|(range, _)| range),
        )
    }

    fn open_with(
        source: Arc<SourceState>,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        check: fn(&mut super::BudgetReader, &SourceState) -> Result<(), ArchiveError>,
    ) -> Result<Option<(Self, u64)>, ArchiveError> {
        if !Self::supports(&source, entry) {
            return Ok(None);
        }
        let record = source.record(entry)?;
        let mut reader = open_source_reader(&source, limits, cancel)?;
        check(&mut reader, &source)?;
        let local = validate_local(
            &mut reader,
            record,
            source.footer.directory_offset,
            Some(policy.choice_for(entry)),
        )?;
        let payload = SourceWindow::new(local.data_start, record.raw.size)?;
        if payload.end() != local.data_end {
            return Err(ArchiveError::InvalidArchive(
                "Stored payload length disagrees".into(),
            ));
        }
        if record.raw.flags() & DESCRIPTOR_FLAG != 0 {
            validate_descriptor(
                &mut reader,
                record,
                local.data_end,
                source.footer.directory_offset,
            )?;
        }
        pin_data_start(record, local.data_start)?;
        check_session_source(&mut reader, &source)?;
        Ok(Some((Self { source, payload }, reader.bytes_read())))
    }

    pub(super) fn size(&self) -> u64 {
        self.payload.len()
    }

    /// Each request uses its own checked handle, token and budget. A canceled
    /// request cannot invalidate later requests from the same document.
    pub(super) fn read_with_usage(
        &self,
        offset: u64,
        bytes: &mut [u8],
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<u64, ArchiveError> {
        cancel.check()?;
        let mut reader = open_source_reader(&self.source, limits, cancel)?;
        check_session_source(&mut reader, &self.source)?;
        if !bytes.is_empty() {
            let window = self.payload.narrow(offset, bytes.len() as u64)?;
            reader.seek(SeekFrom::Start(window.start()))?;
            reader.read_exact(bytes)?;
            check_session_source(&mut reader, &self.source)?;
        }
        Ok(reader.bytes_read())
    }
}

impl RangeReader for StoredZipRange {
    fn read_at(
        &self,
        offset: u64,
        bytes: &mut [u8],
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        self.read_with_usage(offset, bytes, limits, cancel)
            .map(|_| ())
    }
}
