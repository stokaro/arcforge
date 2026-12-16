//! Byte-preserving export, preview and hashing share the same chain walk.
use std::fs::File;
use std::io::{self, Write};
use std::ops::Range;
use std::time::Instant;

use super::super::registry::{ArchiveSession, EntryAccess};
use super::super::source::ReadSource;
use super::super::{
    ArchiveError, ArchiveLimits, ArchiveStream, CancellationToken, DownloadMark, EntryId,
    EntryStream, FilenamePolicy, FormatDetail, OpenPhase, OpenProgress, OpenProgressSink,
    ProviderMetadataProperties, StreamLimits, StreamProgress, StreamTotals, StreamedEntry,
};
use super::directory::{Member, hex};
use super::installer::{Index, Payload};
use super::layout::{Document, Stream, bad};
use crate::archive::cab::{decode::FolderReader, format::Method, set::CabinetSet};
use crate::archive::source::PartFile;
use std::cell::Cell;
use std::sync::Arc;

enum Body<'a> {
    Directory,
    Raw(&'a Stream),
    Table(&'a [u8]),
    Loose(&'a Arc<PartFile>),
    Cabinet(&'a CabinetSet, usize, &'a Range<u64>),
}

impl Body<'_> {
    fn size(&self) -> u64 {
        match self {
            Self::Directory => 0,
            Self::Raw(s) => s.len,
            Self::Table(bytes) => bytes.len() as u64,
            Self::Loose(file) => file.len(),
            Self::Cabinet(set, i, _) => u64::from(set.files[*i].record.size),
        }
    }

    fn plain_read(
        &self,
        doc: &Document,
        offset: u64,
        buf: &mut [u8],
    ) -> Result<usize, ArchiveError> {
        match self {
            Self::Raw(stream) => stream.read_at(&doc.source, offset, buf),
            Self::Loose(file) => file.read_at(offset, buf),
            Self::Table(bytes) => {
                let data = bytes
                    .get(offset as usize..)
                    .ok_or_else(|| bad("invalid table offset"))?;
                let count = buf.len().min(data.len());
                buf[..count].copy_from_slice(&data[..count]);
                Ok(count)
            }
            Self::Cabinet(..) | Self::Directory => Err(bad("expected a stored stream")),
        }
    }
}

#[derive(Debug)]
pub(super) struct CompoundSession {
    pub document: Document,
    pub marked: File,
    pub projection: Option<Index>,
}

impl CompoundSession {
    fn check(&self) -> Result<(), ArchiveError> {
        self.document.source.check_unchanged()?;
        if let Some(index) = &self.projection {
            index.check()?;
        }
        Ok(())
    }

    fn item(&self, id: EntryId) -> Option<&super::installer::Item> {
        let idx = usize::try_from(id)
            .ok()?
            .checked_sub(self.document.members.len())?;
        self.projection.as_ref()?.items.get(idx)
    }

    fn body(&self, id: EntryId) -> Result<Body<'_>, ArchiveError> {
        if let Some(item) = self.item(id) {
            return match &item.payload {
                Payload::Directory => Ok(Body::Directory),
                Payload::Table(data) => Ok(Body::Table(data)),
                Payload::Loose(file) => Ok(Body::Loose(file)),
                Payload::Cabinet { set, index, input } => Ok(Body::Cabinet(set, *index, input)),
                Payload::Unavailable(e) => Err(e.clone()),
            };
        }
        let member = self.member(id)?;
        Ok(if member.slot.storage {
            Body::Directory
        } else {
            Body::Raw(&member.stream)
        })
    }
    fn member(&self, id: EntryId) -> Result<&Member, ArchiveError> {
        usize::try_from(id)
            .ok()
            .and_then(|i| self.document.members.get(i))
            .ok_or(ArchiveError::EntryNotFound(id))
    }
}

impl ArchiveSession for CompoundSession {
    fn damage(&self) -> Option<String> {
        self.projection.as_ref()?.damage.clone()
    }
    fn unlisted_part(&self) -> Option<String> {
        self.projection.as_ref()?.unlisted.clone()
    }
    fn volume_files(&self) -> Vec<std::path::PathBuf> {
        let Some(parts) = self.projection.as_ref().and_then(|i| i.parts.as_ref()) else {
            return Vec::new();
        };
        let mut files = parts
            .files()
            .iter()
            .map(|p| p.path().to_owned())
            .collect::<Vec<_>>();
        if !files.is_empty() {
            files.insert(0, self.document.source.path().to_owned());
        }
        files
    }
    fn has_shared_inputs(&self) -> bool {
        self.projection
            .as_ref()
            .and_then(|i| i.parts.as_ref())
            .is_some_and(|parts| !parts.files().is_empty())
    }
    fn source_length(&self) -> Option<u64> {
        let initial = self.document.source.len();
        let Some(parts) = self.projection.as_ref().and_then(|i| i.parts.as_ref()) else {
            return Some(initial);
        };
        parts
            .files()
            .iter()
            .try_fold(initial, |total, part| total.checked_add(part.len()))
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
        self.check()
    }
    fn metadata_properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let d = &self.document;
        let info = if let Some(item) = entry.and_then(|id| self.item(id)) {
            vec![FormatDetail::new("Installer source", item.source.clone())]
        } else if let Some(id) = entry {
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
        self.body(id).map(|_| ())
    }

    fn preview_within(&self, id: EntryId, limits: &ArchiveLimits) -> bool {
        self.body(id).is_ok_and(|body| {
            if body.size() > limits.max_preview_bytes {
                return false;
            }
            if let Body::Cabinet(set, i, input) = body {
                let file = &set.files[i];
                let stored = set.folders[file.folder].method == Method::Stored;
                let input = input.end - input.start;
                return input <= limits.max_read_bytes
                    && input <= limits.max_preview_compressed_bytes
                    && (stored || file.end() <= limits.max_preview_bytes)
                    && limits
                        .decoder_memory
                        .check(set.decoder_memory(file.folder))
                        .is_ok();
            }
            !matches!(body, Body::Directory)
                && body.size() <= limits.max_preview_compressed_bytes
                && body.size() <= limits.max_read_bytes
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
        if matches!(self.body(id)?, Body::Directory) {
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
        self.check()?;
        Ok(Box::new(Reader {
            session: self,
            limits: limits.clone(),
            cancel: cancel.clone(),
            started,
            totals: StreamTotals::default(),
            failed: None,
            folder: None,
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
    folder: Option<ActiveFolder<'a>>,
}

/// The same cursor is used to cost a selection without decoding it and to
/// decide whether a live decoder can continue into the next member. Input
/// positions are cumulative at block boundaries, output positions are exact.
#[derive(Clone, Copy)]
struct FolderCursor<'a> {
    set: &'a CabinetSet,
    folder: usize,
    output_end: u64,
    input_end: u64,
}

struct ActiveFolder<'a> {
    cursor: FolderCursor<'a>,
    reader: FolderReader<'a>,
    base: u64,
}

impl<'a> Reader<'a> {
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

    fn budget(
        &self,
        totals: &mut StreamTotals,
        cursor: &mut Option<FolderCursor<'a>>,
        body: &Body<'a>,
    ) -> Result<bool, ArchiveError> {
        self.check()?;
        let size = body.size();
        if totals.entries >= self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("compound stream count".into()));
        }
        if size > self.limits.max_entry_bytes
            || size
                > self
                    .limits
                    .max_total_bytes
                    .saturating_sub(totals.bytes_written)
                    .saturating_sub(totals.bytes_discarded)
        {
            return Err(ArchiveError::LimitExceeded(
                "compound stream output bytes".into(),
            ));
        }
        let previous = cursor.take();
        let mut reuse = false;
        let input = match *body {
            Body::Cabinet(set, i, range) => {
                let file = &set.files[i];
                let folder = file.folder;
                self.limits
                    .decoder_memory
                    .check(set.decoder_memory(folder))?;
                let offset = u64::from(file.record.offset);
                let mut packed = range.start;
                let mut position = 0;
                if let Some(last) = previous
                    && std::ptr::eq(last.set, set)
                    && last.folder == folder
                    && last.output_end <= offset
                    && last.input_end >= range.start
                {
                    reuse = true;
                    packed = last.input_end;
                    position = last.output_end;
                }
                // A stored member can start at its own block. The prefix of
                // that block counts toward physical input, not decompression.
                if set.folders[folder].method != Method::Stored {
                    let discard = offset - position;
                    if discard
                        > self
                            .limits
                            .max_total_bytes
                            .saturating_sub(totals.bytes_written)
                            .saturating_sub(size)
                            .saturating_sub(totals.bytes_discarded)
                    {
                        return Err(ArchiveError::LimitExceeded(
                            "installer folder decompression bytes".into(),
                        ));
                    }
                    totals.bytes_discarded += discard;
                }
                *cursor = Some(FolderCursor {
                    set,
                    folder,
                    output_end: file.end(),
                    input_end: range.end,
                });
                range
                    .end
                    .checked_sub(packed)
                    .ok_or_else(|| bad("cabinet block order"))?
            }
            Body::Table(_) => 0,
            _ => size,
        };
        if input > self.limits.max_read_bytes.saturating_sub(totals.bytes_read) {
            return Err(ArchiveError::LimitExceeded(
                "compound stream input bytes".into(),
            ));
        }
        totals.entries += 1;
        totals.bytes_read += input;
        totals.bytes_written += size;
        Ok(reuse)
    }

    fn copy(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        let mut planned = self.totals;
        let session = self.session;
        let body = session.body(entry)?;
        let mut cursor = self.folder.as_ref().map(|active| active.cursor);
        let reuse = self.budget(&mut planned, &mut cursor, &body)?;
        let size = body.size();
        session.check()?;
        let mut written = 0;
        let mut sink = Output {
            entry,
            size,
            base: self.totals.bytes_written,
            written: &mut written,
            sink,
            progress,
            cancel: &self.cancel,
            deadline: self.limits.deadline(self.started),
        };
        let result = if let Body::Cabinet(set, i, _) = body {
            let record = &set.files[i];
            let folder = record.folder;
            let offset = u64::from(record.record.offset);
            let cursor = cursor.expect("cabinet budget sets its range");
            if !reuse {
                self.folder = None;
                let base = self.totals.bytes_read;
                let max = self.limits.max_read_bytes;
                let cancel = self.cancel.clone();
                let deadline = sink.deadline;
                let control = Box::new(move |read| {
                    cancel.check()?;
                    if deadline.is_some_and(|d| Instant::now() >= d)
                        || read > max.saturating_sub(base)
                    {
                        return Err(ArchiveError::LimitExceeded(
                            "installer cabinet input or time".into(),
                        ));
                    }
                    Ok(())
                });
                let reader = FolderReader::new(set, folder, offset, control)?;
                self.folder = Some(ActiveFolder {
                    cursor,
                    reader,
                    base,
                });
            }
            let active = self.folder.as_mut().expect("selected above");
            active.cursor = cursor;
            let reader = &mut active.reader;
            let start = reader.position();
            let solid = set.folders[folder].method != Method::Stored;
            let before = self.totals.bytes_discarded;
            let discarded = Cell::new(before);
            let result = reader
                .skip_to(offset, &mut |pos| {
                    if solid {
                        discarded.set(before.saturating_add(pos - start))
                    }
                })
                .and_then(|()| {
                    reader
                        .copy(size, &mut |bytes| sink.send(bytes, discarded.get()))
                        .map(|_| ())
                });
            self.totals.bytes_read = active.base + reader.bytes_read();
            self.totals.bytes_discarded = discarded.get();
            result
        } else {
            self.folder = None;
            let mut chunk = [0; 32 * 1024];
            (|| {
                while *sink.written < size {
                    sink.check()?;
                    let n = body.plain_read(&session.document, *sink.written, &mut chunk)?;
                    if n == 0 {
                        return Err(bad("truncated stream"));
                    }
                    if !matches!(body, Body::Table(_)) {
                        self.totals.bytes_read += n as u64;
                    }
                    sink.send(&chunk[..n], self.totals.bytes_discarded)?;
                }
                Ok::<_, ArchiveError>(())
            })()
        };
        self.totals.bytes_written += written;
        result?;
        self.check()?;
        session.check()?;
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
            let mut cursor = self.folder.as_ref().map(|f| f.cursor);
            for entry in entries {
                let body = self.session.body(entry)?;
                self.budget(&mut totals, &mut cursor, &body)?;
            }
            self.session.check()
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
        self.session.check()?;
        Ok(self.totals)
    }
}

struct Output<'a> {
    entry: EntryId,
    size: u64,
    base: u64,
    written: &'a mut u64,
    sink: &'a mut dyn Write,
    progress: &'a mut dyn FnMut(StreamProgress),
    cancel: &'a CancellationToken,
    deadline: Option<Instant>,
}

impl Output<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self.deadline.is_some_and(|end| Instant::now() >= end) {
            return Err(ArchiveError::LimitExceeded("compound stream time".into()));
        }
        Ok(())
    }
    fn send(&mut self, mut remaining: &[u8], discarded: u64) -> Result<(), ArchiveError> {
        while !remaining.is_empty() {
            self.check()?;
            match self.sink.write(remaining) {
                Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero).into()),
                Ok(count) if count <= remaining.len() => {
                    *self.written += count as u64;
                    remaining = &remaining[count..];
                }
                Ok(_) => return Err(io::Error::other("invalid byte count from output").into()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            }
        }
        (self.progress)(StreamProgress {
            entry_id: self.entry,
            bytes_discarded: discarded,
            entry_bytes_written: *self.written,
            total_bytes_written: self.base + *self.written,
            entry_size: self.size,
        });
        Ok(())
    }
}
