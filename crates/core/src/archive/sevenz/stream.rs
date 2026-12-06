//! Keep the current solid block decoder alive between selected entries.

use std::cell::{Cell, RefCell};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::rc::Rc;

use crc32fast::Hasher;
use lzma_rust2::filter::{bcj::BcjReader, delta::DeltaReader};
use lzma_rust2::{Lzma2Reader, LzmaReader};
use sevenz_rust2::ArchiveEntry as SevenZipEntry;

use super::super::source::SourceWindow;
use super::super::{
    ArchiveError, ArchiveLimits, ArchiveSession, ArchiveStream, CancellationToken, DecoderMemory,
    DownloadMark, EntryAccess, EntryId, EntryKind, EntryStream, FilenamePolicy, FormatDetail,
    OpenPhase, OpenProgress, OpenProgressSink, ProviderMetadataProperties, StreamLimits,
    StreamProgress, StreamTotals, StreamedEntry,
};
use super::{
    Binding, BlockLayout, BudgetReader, Filter, Method, Session, SourceStamp, invalid, kind,
    unsupported,
};

const CHUNK_BYTES: usize = 64 * 1024;
/// Decoded bytes a BCJ filter may read past the end of an entry before it
/// returns the entry's last bytes. The preview budget charges them.
const FILTER_LOOKAHEAD: u64 = 16;

impl Session {
    /// The bytes of the entries before `index` in its solid block
    /// `layout`, which a read of it decodes first.
    fn prefix_bytes(&self, layout: &BlockLayout, index: usize) -> u64 {
        self.archive
            .files
            .get(layout.first_entry..index)
            .unwrap_or_default()
            .iter()
            .fold(0_u64, |total, file| total.saturating_add(file.size))
    }

    fn open_reader(
        &self,
        binding: Binding<'_>,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<BudgetReader, ArchiveError> {
        cancel.check()?;
        let file = binding.open()?;
        if SourceStamp::read(&file)? != self.stamp
            || same_file::Handle::from_file(file.try_clone()?)? != self.identity
        {
            return Err(ArchiveError::SourceChanged);
        }
        let mut reader = BudgetReader::windowed(
            file,
            SourceWindow::new(0, self.stamp.size)?,
            None,
            limits,
            cancel,
        );
        self.verify(&mut reader, binding)?;
        Ok(reader)
    }

    fn entries<'a>(
        &'a self,
        binding: Binding<'a>,
        limits: &StreamLimits,
        read_limits: &ArchiveLimits,
        packed_limit: u64,
        cancel: &CancellationToken,
    ) -> Result<Entries<'a>, ArchiveError> {
        Ok(Entries {
            session: self,
            binding,
            input: SharedInput {
                reader: Rc::new(RefCell::new(self.open_reader(
                    binding,
                    read_limits,
                    cancel,
                )?)),
                remaining: Rc::new(Cell::new(packed_limit)),
            },
            cursor: None,
            limits: limits.clone(),
            totals: StreamTotals::default(),
            decoded: 0,
            decoded_remaining: Rc::new(Cell::new(limits.max_total_bytes)),
            failure: None,
            damaged_block: None,
        })
    }
    pub(super) fn stream_for<'a>(
        &'a self,
        binding: Binding<'a>,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        let read_limits = ArchiveLimits {
            max_read_bytes: limits.max_read_bytes,
            operation_timeout: limits.operation_timeout,
            ..self.limits.clone()
        };
        Ok(Box::new(self.entries(
            binding,
            limits,
            &read_limits,
            limits.max_read_bytes,
            cancel,
        )?))
    }
}

impl ArchiveSession for Session {
    fn solid_group(&self, entry: EntryId) -> Option<u64> {
        let (index, record) = self.entry(entry).ok()?;
        let block =
            self.archive.stream_map.file_block_index[index].filter(|_| record.has_stream)?;
        let layout = &self.blocks[block];
        (layout.end_entry - layout.first_entry > 1).then_some(block as u64)
    }

    fn metadata_properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let filter = entry
            .and_then(|id| self.entry(id).ok())
            .and_then(|(index, _)| self.archive.stream_map.file_block_index[index])
            .and_then(|block| self.blocks[block].decoder.as_ref().ok())
            .and_then(|decoder| decoder.filter);
        let mut details = vec![
            FormatDetail::new(
                "Solid",
                if self.archive.is_solid { "Yes" } else { "No" }.into(),
            ),
            FormatDetail::new("Compression blocks", self.blocks.len().to_string()),
        ];
        if let Some(filter) = filter {
            details.push(FormatDetail::new("Filter", filter.name().into()));
        }
        ProviderMetadataProperties {
            header_encrypted: Some(false),
            volume_count: Some(1),
            format_details: details,
            ..ProviderMetadataProperties::default()
        }
    }

    fn check_entry(&self, access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        let (index, record) = self.entry(id)?;
        match (access, kind(record)) {
            (_, EntryKind::Special | EntryKind::Symlink) => {
                return Err(unsupported("links, anti-items, and special files"));
            }
            (EntryAccess::Preview, EntryKind::Directory) => {
                return Err(unsupported("folder preview"));
            }
            _ => {}
        }
        if record.has_stream {
            self.archive.stream_map.file_block_index[index]
                .map(|block| self.blocks[block].decoder.clone())
                .ok_or_else(|| invalid("entry has no compression block"))??;
            if access == EntryAccess::Preview && !record.has_crc {
                return Err(unsupported("preview needs a recorded entry checksum"));
            }
        }
        Ok(())
    }

    fn verify_metadata(
        &self,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        self.open_reader(Binding::Archive(&self.path), limits, cancel)
            .map(drop)
    }

    fn bytes_read_opening(&self) -> Option<u64> {
        Some(self.opened_read)
    }

    fn preview_within(&self, id: EntryId, limits: &ArchiveLimits) -> bool {
        if !self.recheck_within(limits) {
            return false;
        }
        let Ok((index, record)) = self.entry(id) else {
            return true;
        };
        let Some(layout) =
            self.archive.stream_map.file_block_index[index].map(|block| &self.blocks[block])
        else {
            return true;
        };
        // A solid entry decodes every entry before it in its block, and a
        // BCJ filter reads a little ahead. The preview's size limit holds
        // all of it.
        let prefix = self.prefix_bytes(layout, index);
        let lookahead = match layout.decoder.as_ref().ok().and_then(|spec| spec.filter) {
            Some(Filter::X86 | Filter::Arm64) => FILTER_LOOKAHEAD,
            _ => 0,
        };
        let decoded = prefix.saturating_add(record.size).saturating_add(lookahead);
        if decoded > limits.max_preview_bytes {
            return false;
        }
        // The block's dictionary, cut to the block, within what the
        // preview's decoder may take.
        if let Ok(spec) = &layout.decoder
            && limits
                .decoder_memory
                .limit_for(spec.method.memory(layout.size))
                .is_some()
        {
            return false;
        }
        // The packed bytes to the entry's end, in proportion to the block,
        // with one read chunk of slack: the packed limit and the read limit
        // hold them, and the read limit also the header read again.
        let packed = if layout.size == 0 {
            layout.packed_size
        } else {
            let share = u128::from(layout.packed_size) * u128::from(decoded.min(layout.size))
                / u128::from(layout.size);
            (share as u64)
                .saturating_add(CHUNK_BYTES as u64)
                .min(layout.packed_size)
        };
        packed <= limits.max_preview_compressed_bytes
            && self.opened_read.saturating_add(packed) <= limits.max_read_bytes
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

    /// The entry's bytes, as Copying of its size, and apart from them the
    /// entries before it in its solid block, decoded of their sizes.
    fn preview_with_progress(
        &self,
        id: EntryId,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.check_entry(EntryAccess::Preview, id)?;
        // A preview reads the header again; work the user did not start
        // keeps the entry and metadata budgets of its limits for that.
        if !self.recheck_within(limits) {
            return Err(ArchiveError::LimitExceeded(
                "snapshot exceeds operation metadata limits".into(),
            ));
        }
        let (index, record) = self.entry(id)?;
        let to_reach = self.archive.stream_map.file_block_index[index]
            .map(|block| self.prefix_bytes(&self.blocks[block], index));
        let preview_limits = StreamLimits {
            max_entries: 1,
            max_entry_bytes: limits.max_preview_bytes,
            max_total_bytes: limits.max_preview_bytes,
            max_read_bytes: limits.max_read_bytes,
            operation_timeout: limits.operation_timeout,
            decoder_memory: limits.decoder_memory,
        };
        let mut entries = self.entries(
            Binding::Archive(&self.path),
            &preview_limits,
            limits,
            limits.max_preview_compressed_bytes,
            cancel,
        )?;
        let count = usize::try_from(record.size)
            .ok()
            .filter(|&size| size as u64 <= limits.max_preview_bytes)
            .ok_or_else(|| ArchiveError::LimitExceeded("7z preview entry bytes".into()))?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(count)
            .map_err(|_| ArchiveError::LimitExceeded("7z preview allocation".into()))?;
        entries.copy_entry(id, &mut bytes, &mut |at| {
            progress.report(
                OpenProgress::bytes(
                    OpenPhase::Copying,
                    at.entry_bytes_written,
                    Some(record.size),
                )
                .decoded(at.bytes_discarded, to_reach),
            );
        })?;
        Box::new(entries).finish()?;
        Ok(bytes)
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        self.stream_for(Binding::Archive(&self.path), limits, cancel)
    }
}

#[derive(Clone)]
struct SharedInput {
    reader: Rc<RefCell<BudgetReader>>,
    remaining: Rc<Cell<u64>>,
}

impl Read for SharedInput {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        let remaining = self.remaining.get();
        if remaining == 0 {
            return Err(io::Error::other(ArchiveError::LimitExceeded(
                "7z packed payload bytes".into(),
            )));
        }
        let length = output
            .len()
            .min(usize::try_from(remaining).unwrap_or(usize::MAX));
        let count = self.reader.borrow_mut().read(&mut output[..length])?;
        self.remaining.set(remaining - count as u64);
        Ok(count)
    }
}

type Packed = BufReader<io::Take<SharedInput>>;

enum Decoder {
    Stored(Packed),
    Lzma(Box<LzmaReader<Packed>>),
    Lzma2(Box<Lzma2Reader<Packed>>),
}

impl Decoder {
    fn finish_packed(self) -> Result<(), ArchiveError> {
        let input = match self {
            Self::Stored(input) => input,
            Self::Lzma(reader) => {
                let (input, unread) = reader.into_parts();
                if !unread.is_empty() {
                    return Err(invalid("unconsumed packed LZMA bytes"));
                }
                input
            }
            Self::Lzma2(reader) => reader.into_inner(),
        };
        if !input.buffer().is_empty() || input.get_ref().limit() != 0 {
            return Err(invalid("compressed data does not fill the packed block"));
        }
        Ok(())
    }
}

impl Read for Decoder {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Stored(reader) => reader.read(output),
            Self::Lzma(reader) => reader.read(output),
            Self::Lzma2(reader) => reader.read(output),
        }
    }
}

// Charge decoded work upstream of BCJ's fixed-size lookahead buffer. The
// counter survives a cursor restart and counts even discarded lookahead.
struct BudgetedDecoder {
    decoder: Decoder,
    remaining: Rc<Cell<u64>>,
}

impl Read for BudgetedDecoder {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        let remaining = self.remaining.get();
        if remaining == 0 {
            // A one-byte EOF probe permits an exactly full valid block and
            // prevents decoding another chunk to fill the filter buffer.
            match self.decoder.read(&mut [0]) {
                Ok(0) => return Ok(0),
                Err(error)
                    if !matches!(
                        error.kind(),
                        io::ErrorKind::InvalidInput
                            | io::ErrorKind::InvalidData
                            | io::ErrorKind::UnexpectedEof
                    ) =>
                {
                    return Err(error);
                }
                // An invalid decoder read can still have produced a byte.
                // Treat it like surplus so Test cannot retry on another block.
                _ => {}
            }
            return Err(io::Error::other(ArchiveError::LimitExceeded(
                "7z decoded bytes, including solid prefix and filter lookahead".into(),
            )));
        }
        let length = output
            .len()
            .min(usize::try_from(remaining).unwrap_or(usize::MAX));
        let result = self.decoder.read(&mut output[..length]);
        // The decoder can produce bytes before detecting a damaged chunk.
        // Charge the full request on error because Read cannot report them.
        let charged = result.as_ref().copied().unwrap_or(length);
        self.remaining.set(remaining - charged as u64);
        result
    }
}

enum BlockOutput {
    Plain(BudgetedDecoder),
    Bcj(Box<BcjReader<BudgetedDecoder>>),
    Delta(Box<DeltaReader<BudgetedDecoder>>),
}

impl BlockOutput {
    fn new(decoder: BudgetedDecoder, filter: Option<Filter>) -> Self {
        match filter {
            None => Self::Plain(decoder),
            Some(Filter::X86) => Self::Bcj(Box::new(BcjReader::new_x86(decoder, 0))),
            Some(Filter::Arm64) => Self::Bcj(Box::new(BcjReader::new_arm64(decoder, 0))),
            Some(Filter::Delta { distance }) => {
                Self::Delta(Box::new(DeltaReader::new(decoder, usize::from(distance))))
            }
        }
    }

    fn finish(mut self) -> Result<(), ArchiveError> {
        if self.read(&mut [0]).map_err(super::decoder_error)? != 0 {
            return Err(invalid("surplus bytes at the end of a block"));
        }
        let meter = match self {
            Self::Plain(meter) => meter,
            Self::Bcj(reader) => reader.into_inner(),
            Self::Delta(reader) => reader.into_inner(),
        };
        meter.decoder.finish_packed()
    }
}

impl Read for BlockOutput {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(reader) => reader.read(output),
            Self::Bcj(reader) => reader.read(output),
            Self::Delta(reader) => reader.read(output),
        }
    }
}

struct Cursor {
    block: usize,
    next_entry: usize,
    decoder: BlockOutput,
    block_crc: Hasher,
}

impl Cursor {
    fn start(
        block_index: usize,
        layout: &BlockLayout,
        input: &SharedInput,
        decoded_remaining: &Rc<Cell<u64>>,
        memory: DecoderMemory,
    ) -> Result<Self, ArchiveError> {
        let spec = layout.decoder.clone()?;
        // Checked before anything is allocated for the block's window.
        memory.check(spec.method.memory(layout.size))?;
        #[cfg(test)]
        crate::archive::extraction::decode_passes::started();
        input
            .reader
            .borrow_mut()
            .seek(SeekFrom::Start(layout.start))?;
        let input = BufReader::with_capacity(CHUNK_BYTES, input.clone().take(layout.packed_size));
        let decoder = match spec.method {
            Method::Stored => Decoder::Stored(input),
            Method::Lzma {
                dictionary,
                properties,
            } => {
                let window = super::window(dictionary, layout.size);
                let mut reader =
                    LzmaReader::new_with_props(input, layout.size, properties, window, None)
                        .map_err(super::decoder_error)?;
                reader.set_relaxed_end_condition(false);
                Decoder::Lzma(Box::new(reader))
            }
            Method::Lzma2 { dictionary } => Decoder::Lzma2(Box::new(Lzma2Reader::new(
                input,
                super::window(dictionary, layout.size),
                None,
            ))),
        };
        Ok(Self {
            block: block_index,
            next_entry: layout.first_entry,
            decoder: BlockOutput::new(
                BudgetedDecoder {
                    decoder,
                    remaining: Rc::clone(decoded_remaining),
                },
                spec.filter,
            ),
            block_crc: Hasher::new(),
        })
    }
}

struct Entries<'a> {
    session: &'a Session,
    binding: Binding<'a>,
    input: SharedInput,
    cursor: Option<Cursor>,
    limits: StreamLimits,
    totals: StreamTotals,
    decoded: u64,
    decoded_remaining: Rc<Cell<u64>>,
    failure: Option<ArchiveError>,
    // Test continues at the next block after damage instead of decoding this
    // block's prefix again for every remaining entry.
    damaged_block: Option<usize>,
}

impl Entries<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        self.input.reader.borrow().check()
    }

    fn selection_fits(&self, count: u64, size: u64) -> Result<(), ArchiveError> {
        if count <= self.limits.max_entries && size <= self.limits.max_total_bytes {
            Ok(())
        } else {
            Err(ArchiveError::LimitExceeded(
                "7z selected entry count or bytes".into(),
            ))
        }
    }

    fn copy(
        &mut self,
        id: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.check()?;
        self.session.check_entry(EntryAccess::Extract, id)?;
        let (index, entry) = self.session.entry(id)?;
        self.selection_fits(
            self.totals.entries.saturating_add(1),
            self.totals.bytes_written.saturating_add(entry.size),
        )?;
        if entry.size > self.limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded("7z entry bytes".into()));
        }
        let before = self.totals.bytes_written;
        let verified = if entry.has_stream {
            let block = self.session.archive.stream_map.file_block_index[index]
                .ok_or_else(|| invalid("entry has no compression block"))?;
            if self.damaged_block == Some(block) {
                return Err(unsupported("entry follows damage in its solid block"));
            }
            let layout = &self.session.blocks[block];
            let mut cursor = match self.cursor.take() {
                Some(cursor) if cursor.block == block && cursor.next_entry <= index => cursor,
                _ => Cursor::start(
                    block,
                    layout,
                    &self.input,
                    &self.decoded_remaining,
                    self.limits.decoder_memory,
                )?,
            };
            // The members before the entry in its solid block are decoded
            // and discarded. They have no cap beyond the decoded budget, so
            // report them as they go, and keep the count when a member fails.
            let session = self.session;
            for previous in &session.archive.files[cursor.next_entry..index] {
                let discarded = Cell::new(self.totals.bytes_discarded);
                let read = self.read_member(&mut cursor, previous, |chunk, _| {
                    discarded.set(discarded.get().saturating_add(chunk.len() as u64));
                    progress(StreamProgress {
                        entry_id: id,
                        bytes_discarded: discarded.get(),
                        entry_bytes_written: 0,
                        total_bytes_written: before,
                        entry_size: entry.size,
                    });
                    Ok(())
                });
                self.totals.bytes_discarded = discarded.get();
                read?;
            }
            let discarded = self.totals.bytes_discarded;
            self.read_member(&mut cursor, entry, |chunk, total| {
                write_output(sink, chunk, total, |total| {
                    progress(StreamProgress {
                        entry_id: id,
                        bytes_discarded: discarded,
                        entry_bytes_written: total - before,
                        total_bytes_written: total,
                        entry_size: entry.size,
                    })
                })
            })?;
            cursor.next_entry = index + 1;
            if cursor.next_entry == layout.end_entry {
                self.check()?;
                cursor.decoder.finish()?;
                let actual = cursor.block_crc.finalize();
                if layout.crc.is_some_and(|expected| actual != expected) {
                    return Err(invalid("block CRC-32 mismatch"));
                }
                entry.has_crc || (layout.first_entry == index && layout.crc.is_some())
            } else {
                self.cursor = Some(cursor);
                entry.has_crc
            }
        } else {
            true
        };
        self.totals.entries += 1;
        Ok(StreamedEntry {
            entry_id: id,
            bytes_written: self.totals.bytes_written - before,
            crc32_verified: verified,
        })
    }

    fn read_member(
        &mut self,
        cursor: &mut Cursor,
        entry: &SevenZipEntry,
        mut output: impl FnMut(&[u8], &mut u64) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        self.check()?;
        let end = self
            .decoded
            .checked_add(entry.size)
            .filter(|&size| size <= self.limits.max_total_bytes)
            .ok_or_else(|| {
                ArchiveError::LimitExceeded("7z decoded bytes, including solid prefix".into())
            })?;
        let mut crc = Hasher::new();
        let mut buffer = [0; CHUNK_BYTES];
        while self.decoded < end {
            self.check()?;
            let count = (end - self.decoded).min(CHUNK_BYTES as u64) as usize;
            let count = cursor
                .decoder
                .read(&mut buffer[..count])
                .map_err(super::decoder_error)?;
            if count == 0 {
                return Err(invalid("truncated entry payload"));
            }
            self.decoded += count as u64;
            let chunk = &buffer[..count];
            crc.update(chunk);
            cursor.block_crc.update(chunk);
            output(chunk, &mut self.totals.bytes_written)?;
        }
        if entry.has_crc && crc.finalize() != entry.crc as u32 {
            return Err(invalid("entry CRC-32 mismatch"));
        }
        Ok(())
    }
}

fn write_output(
    sink: &mut dyn Write,
    mut bytes: &[u8],
    total: &mut u64,
    mut progress: impl FnMut(u64),
) -> Result<(), ArchiveError> {
    while !bytes.is_empty() {
        let count = match sink.write(bytes) {
            Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero).into()),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        *total += count as u64;
        bytes = &bytes[count..];
        progress(*total);
    }
    Ok(())
}

impl EntryStream for Entries<'_> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        let result = (|| {
            self.check()?;
            let mut count = 0_u64;
            let mut size = 0_u64;
            // The most memory a selected entry's block takes, checked once
            // for the selection: a block's memory is one figure, and the
            // check may measure the memory available.
            let mut memory = None;
            for id in entries {
                self.check()?;
                self.session.check_entry(EntryAccess::Extract, id)?;
                let (index, entry) = self.session.entry(id)?;
                if entry.size > self.limits.max_entry_bytes {
                    return Err(ArchiveError::LimitExceeded("7z entry bytes".into()));
                }
                size = size
                    .checked_add(entry.size)
                    .ok_or_else(|| ArchiveError::LimitExceeded("7z selected entry bytes".into()))?;
                count += 1;
                self.selection_fits(count, size)?;
                if let Some(layout) = self
                    .session
                    .archive
                    .stream_map
                    .file_block_index
                    .get(index)
                    .copied()
                    .flatten()
                    .and_then(|block| self.session.blocks.get(block))
                    && let Ok(spec) = &layout.decoder
                {
                    memory = memory.max(Some(spec.method.memory(layout.size)));
                }
            }
            // Checked before the caller creates anything.
            if let Some(needed) = memory {
                self.limits.decoder_memory.check(needed)?;
            }
            Ok(())
        })();
        self.failure = result.as_ref().err().cloned();
        result
    }

    fn copy_entry(
        &mut self,
        id: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        let result = self.copy(id, sink, progress);
        if matches!(&result, Err(ArchiveError::InvalidArchive(_))) {
            self.damaged_block = self
                .session
                .entry(id)
                .ok()
                .and_then(|(index, _)| self.session.archive.stream_map.file_block_index[index]);
        }
        self.failure = result.as_ref().err().cloned();
        result
    }

    fn resume_after_entry_error(&mut self) -> bool {
        if matches!(
            self.failure,
            Some(ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_))
        ) {
            self.cursor = None;
            self.failure = None;
            true
        } else {
            false
        }
    }

    fn totals(&self) -> StreamTotals {
        StreamTotals {
            bytes_read: self.input.reader.borrow().bytes_read(),
            ..self.totals
        }
    }

    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        Ok(DownloadMark::read(
            self.input.reader.borrow().one_file()?,
            &self.session.path,
        )?)
    }

    fn finish(mut self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        self.check()?;
        self.cursor = None;
        self.session
            .verify(&mut self.input.reader.borrow_mut(), self.binding)?;
        Ok(self.totals())
    }
}
