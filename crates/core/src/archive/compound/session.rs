//! Byte-preserving export, preview and hashing share the same chain walk.
use std::fs::File;
use std::io::{self, Write};
use std::time::Instant;

use super::super::registry::{ArchiveSession, EntryAccess};
use super::super::source::ReadSource;
use super::super::{
    ArchiveError, ArchiveLimits, ArchiveStream, CancellationToken, DownloadMark, EntryId,
    EntryStream, FilenamePolicy, FormatDetail, OpenPhase, OpenProgress, OpenProgressSink,
    ProviderMetadataProperties, StreamLimits, StreamProgress, StreamTotals, StreamedEntry,
};
use super::directory::{Member, hex};
use super::layout::{Document, bad};

#[derive(Debug)]
pub(super) struct CompoundSession {
    pub document: Document,
    pub marked: File,
}

impl CompoundSession {
    fn member(&self, id: EntryId) -> Result<&Member, ArchiveError> {
        usize::try_from(id)
            .ok()
            .and_then(|i| self.document.members.get(i))
            .ok_or(ArchiveError::EntryNotFound(id))
    }
}

impl ArchiveSession for CompoundSession {
    fn source_length(&self) -> Option<u64> {
        Some(self.document.source.len())
    }
    fn bytes_read_opening(&self) -> Option<u64> {
        Some(self.document.read)
    }
    fn later_entries_replace(&self) -> bool {
        false
    }
    fn preview_checks_data(&self) -> bool {
        false
    }
    fn checks(&self) -> Vec<String> {
        vec!["The allocation chains and stream lengths are checked. Compound storage has no data checksum. Document signatures are not checked.".into()]
    }
    fn verify_metadata(
        &self,
        _limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        cancel.check()?;
        self.document.source.check_unchanged()
    }
    fn metadata_properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let d = &self.document;
        let info = if let Some(id) = entry {
            self.member(id)
                .map(|m| m.slot.details())
                .unwrap_or_default()
        } else {
            vec![
                FormatDetail::new("Compound file version", d.version.to_string()),
                FormatDetail::new(
                    "Sector size",
                    format!("{} bytes", if d.version == 3 { 512 } else { 4096 }),
                ),
                FormatDetail::new("Root class ID (stored bytes)", hex(&d.root_class)),
                FormatDetail::new("Checks", self.checks().join(" ")),
            ]
        };
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            format_details: info,
            ..Default::default()
        }
    }
    fn check_entry(&self, _access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        self.member(id).map(|_| ())
    }

    fn preview_within(&self, id: EntryId, limits: &ArchiveLimits) -> bool {
        self.member(id).is_ok_and(|m| {
            !m.slot.storage
                && m.stream.len <= limits.max_preview_bytes
                && m.stream.len <= limits.max_preview_compressed_bytes
                && m.stream.len <= limits.max_read_bytes
        })
    }

    fn preview(
        &self,
        id: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.preview_with_progress(id, policy, limits, cancel, &OpenProgressSink::default())
    }

    fn preview_with_progress(
        &self,
        id: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<u8>, ArchiveError> {
        if self.member(id)?.slot.storage {
            return Err(ArchiveError::Unsupported(
                "Select a stream to preview.".into(),
            ));
        }
        let options = StreamLimits {
            max_entries: 1,
            max_entry_bytes: limits.max_preview_bytes,
            max_total_bytes: limits.max_preview_bytes,
            max_read_bytes: limits
                .max_read_bytes
                .min(limits.max_preview_compressed_bytes),
            operation_timeout: limits.operation_timeout,
            decoder_memory: limits.decoder_memory,
        };
        let mut reader = self.begin_stream(policy, &options, cancel)?;
        let mut bytes = Vec::new();
        reader.copy_entry(id, &mut bytes, &mut |item| {
            progress.report(OpenProgress::bytes(
                OpenPhase::Copying,
                item.entry_bytes_written,
                Some(item.entry_size),
            ));
        })?;
        reader.finish()?;
        Ok(bytes)
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        let started = Instant::now();
        cancel.check()?;
        self.document.source.check_unchanged()?;
        Ok(Box::new(Reader {
            session: self,
            limits: limits.clone(),
            cancel: cancel.clone(),
            started,
            totals: StreamTotals::default(),
            failed: None,
        }))
    }
}

struct Reader<'a> {
    session: &'a CompoundSession,
    limits: StreamLimits,
    cancel: CancellationToken,
    started: Instant,
    totals: StreamTotals,
    failed: Option<ArchiveError>,
}

impl Reader<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        self.cancel.check()?;
        if self.started.elapsed() >= self.limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded("compound stream time".into()));
        }
        Ok(())
    }

    fn budget(&self, totals: &mut StreamTotals, id: EntryId) -> Result<(), ArchiveError> {
        self.check()?;
        let size = self.session.member(id)?.stream.len;
        if totals.entries >= self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("compound stream count".into()));
        }
        if size > self.limits.max_entry_bytes
            || size
                > self
                    .limits
                    .max_total_bytes
                    .saturating_sub(totals.bytes_written)
        {
            return Err(ArchiveError::LimitExceeded(
                "compound stream output bytes".into(),
            ));
        }
        if size > self.limits.max_read_bytes.saturating_sub(totals.bytes_read) {
            return Err(ArchiveError::LimitExceeded(
                "compound stream input bytes".into(),
            ));
        }
        totals.entries += 1;
        totals.bytes_read += size;
        totals.bytes_written += size;
        Ok(())
    }

    fn copy(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        let mut planned = self.totals;
        self.budget(&mut planned, entry)?;
        self.session.document.source.check_unchanged()?;
        let stream = &self.session.member(entry)?.stream;
        let mut written = 0;
        let mut chunk = [0; 32 * 1024];
        while written < stream.len {
            self.check()?;
            let (at, left) = stream.extent(written)?;
            let count = left.min(chunk.len() as u64) as usize;
            let n = self
                .session
                .document
                .source
                .read_at(at, &mut chunk[..count])?;
            if n == 0 {
                return Err(bad("truncated stream"));
            }
            self.totals.bytes_read += n as u64;
            let mut remaining = &chunk[..n];
            while !remaining.is_empty() {
                self.check()?;
                match sink.write(remaining) {
                    Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero).into()),
                    Ok(count) if count <= remaining.len() => {
                        self.totals.bytes_written += count as u64;
                        written += count as u64;
                        remaining = &remaining[count..];
                    }
                    Ok(_) => return Err(io::Error::other("invalid byte count from output").into()),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e.into()),
                }
            }
            progress(StreamProgress {
                entry_id: entry,
                bytes_discarded: 0,
                entry_bytes_written: written,
                total_bytes_written: self.totals.bytes_written,
                entry_size: stream.len,
            });
        }
        self.check()?;
        self.session.document.source.check_unchanged()?;
        self.totals.entries += 1;
        Ok(StreamedEntry {
            entry_id: entry,
            bytes_written: written,
            crc32_verified: false,
        })
    }
}

impl EntryStream for Reader<'_> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        let mut totals = self.totals;
        let result = (|| {
            self.check()?;
            for entry in entries {
                self.budget(&mut totals, entry)?;
            }
            self.session.document.source.check_unchanged()
        })();
        if let Err(e) = &result {
            self.failed = Some(e.clone());
        }
        result
    }
    fn copy_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        let result = self.copy(entry, sink, progress);
        if let Err(e) = &result {
            self.failed = Some(e.clone());
        }
        result
    }
    fn totals(&self) -> StreamTotals {
        self.totals
    }
    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        Ok(DownloadMark::read(
            &self.session.marked,
            self.session.document.source.path(),
        )?)
    }
    fn finish(self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        self.check()?;
        self.session.document.source.check_unchanged()?;
        Ok(self.totals)
    }
}
