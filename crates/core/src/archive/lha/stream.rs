//! Bounded member reads. Independent decoders and a shared per-operation
//! physical read budget keep previews, Test and extraction consistent.

use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::sync::Arc;

use delharc::decode::DecoderAny;
use delharc::{LhaDecodeReader, LhaHeader};

use super::{Member, Session, invalid};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveSession, EntryAccess};
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchiveStream, CancellationToken, DownloadMark, EntryId,
    EntryStream, FilenamePolicy, FormatDetail, OpenPhase, OpenProgress, OpenProgressSink,
    ProviderMetadataProperties, StreamLimits, StreamProgress, StreamTotals, StreamedEntry,
};

const CHUNK: usize = 64 * 1024;

pub(super) fn decode(
    reader: &mut BudgetReader,
    member: &Member,
    mut consume: impl FnMut(&BudgetReader, &[u8]) -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    reader.check()?;
    if &member.compression == b"-lhd-" {
        return if member.crc == 0 {
            Ok(())
        } else {
            Err(invalid("nonzero CRC-16 on a directory"))
        };
    }
    reader.seek(SeekFrom::Start(member.start))?;
    let header = LhaHeader {
        compression: member.compression,
        original_size: member.size,
        compressed_size: member.packed,
        file_crc: member.crc,
        ..Default::default()
    };
    // Place the boundary below buffering, so prefetches cannot read a
    // second member or charge its bytes to the first.
    let input = BufReader::new(reader.by_ref().take(member.packed));
    let codec = DecoderAny::new_from_header(&header, input);
    let mut decoder = LhaDecodeReader::default();
    decoder.begin_with_header_and_decoder(header, codec);
    let mut chunk = vec![0; CHUNK];
    let mut left = member.size;
    while left > 0 {
        if let Some(input) = decoder.get_ref() {
            input.get_ref().get_ref().check()?;
        }
        let count = decoder.read(&mut chunk)?;
        if count == 0 || count as u64 > left {
            return Err(invalid("member size mismatch"));
        }
        let input = decoder
            .get_ref()
            .ok_or_else(|| invalid("missing LHA decoder"))?;
        let budget = input.get_ref().get_ref();
        budget.check()?;
        consume(budget, &chunk[..count])?;
        left -= count as u64;
    }
    decoder
        .crc_check()
        .map_err(|_| invalid("member CRC-16 mismatch"))?;
    reader.check()
}

impl Session {
    fn member(&self, id: EntryId) -> Result<&Member, ArchiveError> {
        usize::try_from(id)
            .ok()
            .and_then(|i| self.members.get(i))
            .ok_or_else(|| invalid("unknown entry"))
    }
}

impl ArchiveSession for Session {
    fn metadata_properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let mut details = if entry.is_none() {
            self.details.clone()
        } else {
            Vec::new()
        };
        if let Some(m) = entry.and_then(|id| self.member(id).ok()) {
            details.push(FormatDetail::new("Header level", m.level.to_string()));
            if let Some(mode) = m.mode {
                details.push(FormatDetail::new("Mode", format!("{mode:06o}")));
            }
            if let Some((uid, gid)) = m.owner {
                details.push(FormatDetail::new("User ID", uid.to_string()));
                details.push(FormatDetail::new("Group ID", gid.to_string()));
            }
        }
        ProviderMetadataProperties {
            format_details: details,
            ..Default::default()
        }
    }

    fn bytes_read_opening(&self) -> Option<u64> {
        Some(self.opened_read)
    }

    fn verify_metadata(
        &self,
        _limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        cancel.check()?;
        self.source.check_unchanged()
    }

    fn check_entry(&self, access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        let m = self.member(id)?;
        if access == EntryAccess::Preview && &m.compression == b"-lhd-" {
            return Err(ArchiveError::Unsupported(
                "Select a regular LHA file to preview.".into(),
            ));
        }
        Ok(())
    }

    fn copy_workspace(&self, id: EntryId) -> Result<u64, ArchiveError> {
        Ok(self.member(id)?.decoder_window() + CHUNK as u64 + 8192)
    }

    fn preview(
        &self,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.preview_with_progress(entry, policy, limits, cancel, &OpenProgressSink::default())
    }

    fn preview_with_progress(
        &self,
        entry: EntryId,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.check_entry(EntryAccess::Preview, entry)?;
        let m = self.member(entry)?;
        if m.size > limits.max_preview_bytes || m.packed > limits.max_preview_compressed_bytes {
            return Err(ArchiveError::LimitExceeded("LHA preview bytes".into()));
        }
        self.verify_metadata(limits, cancel)?;
        limits.decoder_memory.check(m.decoder_window())?;
        let mut reader = BudgetReader::over_source(Arc::clone(&self.source), None, limits, cancel);
        let mut bytes = Vec::new();
        decode(&mut reader, m, |_, part| {
            bytes
                .try_reserve(part.len())
                .map_err(|_| ArchiveError::LimitExceeded("LHA preview memory".into()))?;
            bytes.extend_from_slice(part);
            progress.report(OpenProgress::bytes(
                OpenPhase::Copying,
                bytes.len() as u64,
                Some(m.size),
            ));
            Ok(())
        })?;
        self.source.check_unchanged()?;
        Ok(bytes)
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        cancel.check()?;
        self.source.check_unchanged()?;
        let reads = ArchiveLimits {
            max_read_bytes: limits.max_read_bytes,
            operation_timeout: limits.operation_timeout,
            ..ArchiveLimits::default()
        };
        Ok(Box::new(Entries {
            session: self,
            reader: BudgetReader::over_source(Arc::clone(&self.source), None, &reads, cancel),
            limits: limits.clone(),
            totals: StreamTotals::default(),
            failed: false,
        }))
    }
}

struct Entries<'a> {
    session: &'a Session,
    reader: BudgetReader,
    limits: StreamLimits,
    totals: StreamTotals,
    failed: bool,
}

impl Entries<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        if self.failed {
            return Err(invalid("the stream has already failed"));
        }
        self.reader.check()?;
        self.session.source.check_unchanged()
    }

    // Even an error before the first byte (for example a changed source)
    // invalidates the batch. Only a completed operation may clear the flag.
    fn start_operation(&mut self) -> Result<(), ArchiveError> {
        let checked = self.check();
        self.failed = true;
        checked
    }

    fn allow(&self, m: &Member, count: u64, total: u64) -> Result<u64, ArchiveError> {
        self.reader.check()?;
        self.limits.decoder_memory.check(m.decoder_window())?;
        if count >= self.limits.max_entries || m.size > self.limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded(
                "LHA stream entries or member size".into(),
            ));
        }
        total
            .checked_add(m.size)
            .filter(|sum| *sum <= self.limits.max_total_bytes)
            .ok_or_else(|| ArchiveError::LimitExceeded("LHA streamed bytes".into()))
    }
}

impl EntryStream for Entries<'_> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        self.start_operation()?;
        let mut total = self.totals.bytes_written;
        for (n, id) in (self.totals.entries..).zip(entries) {
            total = self.allow(self.session.member(id)?, n, total)?;
        }
        self.failed = false;
        Ok(())
    }

    fn copy_entry(
        &mut self,
        id: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.start_operation()?;
        let m = self.session.member(id)?;
        let start = self.totals.bytes_written;
        self.allow(m, self.totals.entries, start)?;
        decode(&mut self.reader, m, |budget, mut part| {
            while !part.is_empty() {
                budget.check()?;
                let n = match sink.write(part) {
                    Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero).into()),
                    Ok(n) => n,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => return Err(error.into()),
                };
                part = &part[n..];
                self.totals.bytes_written += n as u64;
                progress(StreamProgress {
                    entry_id: id,
                    bytes_discarded: 0,
                    entry_bytes_written: self.totals.bytes_written - start,
                    total_bytes_written: self.totals.bytes_written,
                    entry_size: m.size,
                });
            }
            Ok(())
        })?;
        self.session.source.check_unchanged()?;
        self.totals.entries += 1;
        self.failed = false;
        Ok(StreamedEntry {
            entry_id: id,
            bytes_written: m.size,
            crc32_verified: true,
        })
    }

    fn totals(&self) -> StreamTotals {
        StreamTotals {
            bytes_read: self.reader.bytes_read(),
            ..self.totals
        }
    }

    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        if let Some(origin) = self.session.source.image_origin() {
            return origin.mark();
        }
        if let Some(file) = self.session.source.host_window().transpose()? {
            return Ok(DownloadMark::read(&file.file, &file.path)?);
        }
        Ok(None)
    }

    fn finish(self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        self.check()?;
        Ok(self.totals())
    }
}
