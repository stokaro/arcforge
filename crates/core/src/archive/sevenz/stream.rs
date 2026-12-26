//! Keep the current solid block decoder alive between selected entries.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::rc::Rc;
use std::sync::PoisonError;
use std::sync::atomic::Ordering;

use crc32fast::Hasher;
use lzma_rust2::filter::{bcj::BcjReader, delta::DeltaReader};
use lzma_rust2::{Lzma2Reader, LzmaReader};
use sevenz_rust2::ArchiveEntry as SevenZipEntry;

use super::super::source::{ReadMeter, SourceWindow};
use std::path::Path;

use super::super::extraction::damaged::{AFTER_DAMAGE, problem};
use super::super::registry::WrittenArchive;
use super::super::{
    ArchiveCapability, ArchiveEdits, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSession,
    ArchiveStream, CancellationToken, DecoderMemory, DownloadMark, EntryAccess, EntryId, EntryKind,
    EntryStream, FilenamePolicy, FormatDetail, OpenPhase, OpenProgress, OpenProgressSink,
    PasswordEvidence, PasswordStatus, ProviderMetadataProperties, Publication, ReviewRewrite,
    RewriteMetadataPreview, StreamLimits, StreamProgress, StreamTotals, StreamedEntry,
    WorkProgressSink, ZipReplacementMetadata, ZipReplacementPermissions,
};
use super::{
    Binding, BlockDecoderSpec, BlockLayout, BudgetReader, Filter, Method, Session, SourceStamp,
    aes::{Decrypted, Password},
    invalid, kind, unsupported,
};

const CHUNK_BYTES: usize = 64 * 1024;
/// Decoded bytes a BCJ filter may read past the end of an entry before it
/// returns the entry's last bytes, at most one IA-64 bundle. The preview
/// budget charges them.
const FILTER_LOOKAHEAD: u64 = 16;

impl Session {
    /// The bytes of the entries before `index` in its solid block
    /// `layout`, which a read of it decodes first.
    pub(super) fn prefix_bytes(&self, layout: &BlockLayout, index: usize) -> u64 {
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
        meter: Option<ReadMeter>,
        cancel: &CancellationToken,
    ) -> Result<BudgetReader, ArchiveError> {
        cancel.check()?;
        if let Binding::Parts(source) = binding {
            let mut reader =
                BudgetReader::over_source(std::sync::Arc::clone(source), meter, limits, cancel);
            self.verify(&mut reader, binding, limits)?;
            return Ok(reader);
        }
        let file = binding.open()?;
        if SourceStamp::read(&file)? != self.stamp
            || same_file::Handle::from_file(file.try_clone()?)? != self.identity
        {
            return Err(ArchiveError::SourceChanged);
        }
        let window = self
            .stamp
            .size
            .checked_sub(self.start)
            .ok_or(ArchiveError::SourceChanged)?;
        let mut reader = BudgetReader::windowed(
            file,
            SourceWindow::new(self.start, window)?,
            meter,
            limits,
            cancel,
        );
        self.verify(&mut reader, binding, limits)?;
        Ok(reader)
    }

    fn entries<'a>(
        &'a self,
        binding: Binding<'a>,
        limits: &StreamLimits,
        read_limits: &ArchiveLimits,
        packed_limit: u64,
        meter: Option<ReadMeter>,
        cancel: &CancellationToken,
    ) -> Result<Entries<'a>, ArchiveError> {
        let key = match self.password() {
            Some(password) if self.encrypted_blocks => Some(Password::new(&password)?),
            _ => None,
        };
        Ok(Entries {
            session: self,
            key_fits: key.is_some() && self.password_fits(),
            fitting_block: None,
            key,
            binding,
            input: SharedInput {
                reader: Rc::new(RefCell::new(self.open_reader(
                    binding,
                    read_limits,
                    meter,
                    cancel,
                )?)),
                remaining: Rc::new(Cell::new(packed_limit)),
                header_limits: Rc::new(read_limits.clone()),
            },
            cursor: None,
            limits: limits.clone(),
            totals: StreamTotals::default(),
            decoded: 0,
            decoded_remaining: Rc::new(Cell::new(limits.max_total_bytes)),
            failure: None,
            damaged_block: None,
            ended_damaged: false,
        })
    }
    pub(super) fn stream_for<'a>(
        &'a self,
        binding: Binding<'a>,
        limits: &StreamLimits,
        meter: Option<ReadMeter>,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        let read_limits = self.stream_read_limits(limits);
        Ok(Box::new(self.entries(
            binding,
            limits,
            &read_limits,
            limits.max_read_bytes,
            meter,
            cancel,
        )?))
    }

    fn stream_read_limits(&self, limits: &StreamLimits) -> ArchiveLimits {
        ArchiveLimits {
            max_read_bytes: limits.max_read_bytes,
            operation_timeout: limits.operation_timeout,
            decoder_memory: limits.decoder_memory,
            ..self.limits.clone()
        }
    }

    fn check_entry_with_key(
        &self,
        access: EntryAccess,
        id: EntryId,
        has_key: impl FnOnce() -> bool,
    ) -> Result<(), ArchiveError> {
        let (index, record) = self.entry(id)?;
        match (access, kind(record)) {
            (_, EntryKind::Special) => {
                return Err(unsupported("anti-items and special files"));
            }
            (EntryAccess::Preview, EntryKind::Directory) => {
                return Err(unsupported("folder preview"));
            }
            _ => {}
        }
        if record.has_stream {
            let layout = self.archive.stream_map.file_block_index[index]
                .map(|block| &self.blocks[block])
                .ok_or_else(|| invalid("entry has no compression block"))?;
            layout.decoder.clone()?;
            if layout.encrypted && !has_key() {
                return Err(ArchiveError::PasswordRequired { entry_id: Some(id) });
            }
            if access == EntryAccess::Preview && !record.has_crc {
                return Err(unsupported("preview needs a recorded entry checksum"));
            }
        }
        Ok(())
    }

    /// An encrypted block can check its key with a member CRC, or with
    /// the block's own CRC when the decoder reaches its last member.
    fn password_probe_entry(&self, block: &BlockLayout, preferred: Option<usize>) -> Option<usize> {
        if !block.encrypted || block.decoder.is_err() {
            return None;
        }
        let files = &self.archive.files;
        let member_crc = |index: &usize| {
            let file = &files[*index];
            file.has_stream && file.size > 0 && file.has_crc
        };
        preferred
            .filter(member_crc)
            .or_else(|| (block.first_entry..block.end_entry).find(member_crc))
            .or_else(|| {
                let last = block.end_entry.checked_sub(1)?;
                (block.size > 0 && block.crc.is_some() && files[last].has_stream).then_some(last)
            })
    }
}

impl ArchiveSession for Session {
    /// A link stores its target as its data, which a save keeps under the new
    /// name.
    fn edits_links(&self) -> bool {
        true
    }

    fn hold_file(&mut self, file: File) -> Result<(), ArchiveError> {
        self.identity = same_file::Handle::from_file(file)?;
        Ok(())
    }

    fn matches_host_file(&self, file: &super::super::source::HostFile) -> bool {
        file.matches_handle(&self.identity)
    }

    fn share_folder_decode(&self, first: EntryId, second: EntryId, limits: &StreamLimits) -> bool {
        let Some(block) = self.solid_group(first) else {
            return false;
        };
        let layout = &self.blocks[block as usize];
        self.solid_group(second) == Some(block)
            && layout.size <= limits.max_total_bytes
            && self.opened_read.saturating_add(layout.packed_size) <= limits.max_read_bytes
    }

    fn decoded_before(&self, entry: EntryId) -> u64 {
        self.entry(entry)
            .ok()
            .and_then(|(index, _)| {
                let block = self.archive.stream_map.file_block_index[index]?;
                Some(self.prefix_bytes(&self.blocks[block], index))
            })
            .unwrap_or_default()
    }

    fn solid_group(&self, entry: EntryId) -> Option<u64> {
        let (index, record) = self.entry(entry).ok()?;
        let block =
            self.archive.stream_map.file_block_index[index].filter(|_| record.has_stream)?;
        let layout = &self.blocks[block];
        (layout.end_entry - layout.first_entry > 1).then_some(block as u64)
    }

    fn unlock(
        &self,
        password: &ArchivePassword,
        _entry: Option<EntryId>,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        if !self.encrypted_blocks {
            return Ok(());
        }
        cancel.check()?;
        // 7z keeps no check value: the password is kept, and reading an
        // encrypted entry shows whether it is right.
        Password::new(password)?;
        let mut kept = self.password.lock().unwrap_or_else(PoisonError::into_inner);
        if !kept.as_ref().is_some_and(|kept| kept.same(password)) {
            *kept = Some(password.share());
            self.password_checked.store(false, Ordering::Relaxed);
        }
        Ok(())
    }

    fn unlock_for_extraction(
        &self,
        password: &ArchivePassword,
        entry: Option<EntryId>,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        if !self.encrypted_blocks {
            return self.unlock(password, entry, cancel);
        }
        let blocks = &self.archive.stream_map.file_block_index;
        let requested = match entry {
            Some(id) => {
                let (index, _) = self.entry(id)?;
                blocks[index]
                    .map(|block| (&self.blocks[block], index))
                    .filter(|(block, _)| block.encrypted)
            }
            None => None,
        };
        let probe = if let Some((block, index)) = requested {
            self.password_probe_entry(block, Some(index))
        } else {
            self.blocks
                .iter()
                .find_map(|block| self.password_probe_entry(block, None))
        };
        let id = probe.ok_or_else(|| unsupported("no readable encrypted entry has a checksum to check the password before extraction"))? as EntryId;
        // The candidate is local to this decoder. Other reads of the open
        // document cannot pick it up before this check has passed.
        let key = Password::new(password)?;
        let mut entries = self.entries(
            self.binding(),
            limits,
            &self.stream_read_limits(limits),
            limits.max_read_bytes,
            None,
            cancel,
        )?;
        entries.key = Some(key);
        entries.key_fits = false;
        let (entry, block_checked) = entries.copy(id, &mut io::sink(), &mut |_| {}, false)?;
        Box::new(entries).finish()?;
        if !(entry.crc32_verified || block_checked) {
            return Err(unsupported(
                "the encrypted entry has no checksum to check the password before extraction",
            ));
        }
        cancel.check()?;
        let mut kept = self.password.lock().unwrap_or_else(PoisonError::into_inner);
        *kept = Some(password.share());
        self.password_proven();
        Ok(())
    }

    fn password_status(&self) -> PasswordStatus {
        if !self.encrypted_blocks && !self.metadata.encrypted {
            PasswordStatus::NotNeeded
        } else if self.password().is_none() {
            PasswordStatus::Missing
        } else if self.password_fits() {
            PasswordStatus::Checked
        } else {
            PasswordStatus::Unchecked
        }
    }

    fn forget_password(&self) {
        if !self.metadata.encrypted {
            self.password
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            self.password_checked.store(false, Ordering::Relaxed);
        }
    }

    fn password_for_reopen(&self) -> Option<ArchivePassword> {
        self.password()
    }

    fn check_rename(&self, entry: EntryId, name: &str) -> Result<(), ArchiveError> {
        super::rewrite::check_rename(self, entry, name)
    }

    fn disabled_reason(&self, capability: ArchiveCapability) -> Option<String> {
        super::rewrite::EDITING
            .contains(&capability)
            .then(|| self.edit_blocker())
            .flatten()
            .map(|reason| format!("this 7z archive cannot be edited: {reason}"))
    }

    /// The ZIP write profile does not cover this save.
    fn save_limits(&self, _profile: &StreamLimits) -> StreamLimits {
        StreamLimits::user_started()
    }

    /// A file that replaces another keeps no attributes, as a new one has
    /// none: nothing marks it read-only.
    fn preview_replacement_metadata(
        &self,
        entry: EntryId,
        _edits: ArchiveEdits<'_>,
        _mode: u32,
    ) -> Result<ZipReplacementMetadata, ArchiveError> {
        self.entry(entry)?;
        Ok(ZipReplacementMetadata {
            permissions: ZipReplacementPermissions::ReadOnlyFlag { read_only: false },
            discarded_local_extra_fields: Vec::new(),
            discarded_central_extra_fields: Vec::new(),
        })
    }

    fn preview_rewrite(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        _limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<RewriteMetadataPreview, ArchiveError> {
        super::rewrite::preview(self, policy, edits, destination, publication, cancel)
    }

    fn save_copy_reviewed(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        review: Option<&ReviewRewrite<'_>>,
        progress: &WorkProgressSink,
    ) -> Result<WrittenArchive, ArchiveError> {
        super::rewrite::save(
            self,
            policy,
            edits,
            destination,
            publication,
            limits,
            cancel,
            review,
            progress,
        )
    }

    fn metadata_properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let filter = entry
            .and_then(|id| self.entry(id).ok())
            .and_then(|(index, _)| self.archive.stream_map.file_block_index[index])
            .and_then(|block| self.blocks[block].decoder.as_ref().ok())
            .and_then(|decoder| decoder.filter);
        let mut details = Vec::new();
        if self.start != 0 {
            details.push(FormatDetail::new("Self-extracting", "Yes".into()));
            details.push(FormatDetail::new(
                "Archive starts at",
                format!("byte {}", super::super::source::group_digits(self.start)),
            ));
        }
        details.extend([
            FormatDetail::new(
                "Solid",
                if self.archive.is_solid { "Yes" } else { "No" }.into(),
            ),
            FormatDetail::new("Compression blocks", self.blocks.len().to_string()),
        ]);
        if let Some(filter) = filter {
            details.push(FormatDetail::new("Filter", filter.name().into()));
        }
        if self.encrypted_blocks || self.metadata.encrypted {
            details.push(FormatDetail::new("Encryption", "AES-256".into()));
        }
        ProviderMetadataProperties {
            header_encrypted: Some(self.metadata.encrypted),
            volume_count: Some(1),
            format_details: details,
            ..ProviderMetadataProperties::default()
        }
    }

    fn check_entry(&self, access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        self.check_entry_with_key(access, id, || self.password().is_some())
    }

    /// Every file of a block that ArcForge has no decoder for.
    fn unread_reason(&self, id: EntryId) -> Option<Cow<'_, str>> {
        let (index, record) = self.entry(id).ok()?;
        let block =
            self.archive.stream_map.file_block_index[index].filter(|_| record.has_stream)?;
        let error = self.blocks[block].decoder.as_ref().err()?;
        Some(problem(error).into())
    }

    fn protected_folder_tail(&self, id: EntryId) -> Result<Option<EntryId>, ArchiveError> {
        self.check_entry(EntryAccess::Extract, id)?;
        let (index, entry) = self.entry(id)?;
        if !entry.has_stream || entry.has_crc {
            return Ok(None);
        }
        let block = self.archive.stream_map.file_block_index[index]
            .ok_or_else(|| invalid("entry has no compression block"))?;
        let layout = &self.blocks[block];
        // A CRC for another member can establish a password, but does
        // not cover this member. Only reaching the block end checks it.
        let last = layout.end_entry - 1;
        if layout.crc.is_none() || !self.archive.files[last].has_stream {
            return Err(unsupported(
                "the protected member has no file or block checksum",
            ));
        }
        let last_id = last as EntryId;
        self.check_entry(EntryAccess::Extract, last_id)?;
        Ok((last != index).then_some(last_id))
    }

    fn verify_metadata(
        &self,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        self.open_reader(self.binding(), limits, None, cancel)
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
            Some(filter) if filter.is_bcj() => FILTER_LOOKAHEAD,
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
            self.binding(),
            &preview_limits,
            limits,
            limits.max_preview_compressed_bytes,
            None,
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
        // The preview of a link is its target.
        entries.verify_entry(id, &mut bytes, &mut |at| {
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

    fn supports_positioned_reads(&self) -> bool {
        true
    }

    fn start_positioned(
        &self,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        self.verify_metadata(limits, cancel)
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        self.stream_for(self.binding(), limits, None, cancel)
    }
}

#[derive(Clone)]
pub(super) struct SharedInput {
    // Rechecking the same header at the end must honor this operation's
    // memory allowance even if the original open had a larger budget.
    header_limits: Rc<ArchiveLimits>,
    reader: Rc<RefCell<BudgetReader>>,
    remaining: Rc<Cell<u64>>,
}

impl SharedInput {
    /// The source as `binding` opens it, checked against the session, with
    /// no limit on the packed bytes read: a save's.
    pub(super) fn open(
        session: &Session,
        binding: Binding<'_>,
        limits: &ArchiveLimits,
        meter: Option<ReadMeter>,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        Ok(Self {
            reader: Rc::new(RefCell::new(
                session.open_reader(binding, limits, meter, cancel)?,
            )),
            remaining: Rc::new(Cell::new(u64::MAX)),
            header_limits: Rc::new(limits.clone()),
        })
    }

    /// Read the source where it was put, for a block copied as it is.
    pub(super) fn read_raw(&self, output: &mut [u8]) -> io::Result<usize> {
        self.reader.borrow_mut().read(output)
    }

    pub(super) fn seek_raw(&self, position: SeekFrom) -> io::Result<u64> {
        self.reader.borrow_mut().seek(position)
    }

    /// Check the source once more: the same file, stamp and header.
    pub(super) fn finish(
        &self,
        session: &Session,
        binding: Binding<'_>,
    ) -> Result<(), ArchiveError> {
        let mut reader = self.reader.borrow_mut();
        reader.check()?;
        session.verify(&mut reader, binding, &self.header_limits)
    }
}

/// The files of one block decoded in order, for a save that codes the
/// block again. Each file's bytes are checked against its CRC as they are
/// read, and the block against its own at its end. A file that is not
/// wanted is decoded and checked too, as the files after it need it.
pub(super) struct BlockFiles<'a> {
    session: &'a Session,
    layout: &'a BlockLayout,
    cursor: Cursor,
    /// The file whose data the decoder gives next, by archive index.
    next: usize,
    /// The bytes left of file `next`, and the CRC of those read.
    remaining: u64,
    crc: Hasher,
}

impl<'a> BlockFiles<'a> {
    pub(super) fn open(
        session: &'a Session,
        block: usize,
        input: &SharedInput,
        key: Option<&Password>,
        memory: DecoderMemory,
    ) -> Result<Self, ArchiveError> {
        let layout = &session.blocks[block];
        let cursor = Cursor::start(
            block,
            layout,
            input,
            &Rc::new(Cell::new(u64::MAX)),
            memory,
            key,
        )
        .map_err(|error| Self::failure(layout, error))?;
        let mut files = Self {
            session,
            layout,
            cursor,
            next: layout.first_entry,
            remaining: 0,
            crc: Hasher::new(),
        };
        files.remaining = files.size(layout.first_entry);
        Ok(files)
    }

    fn size(&self, index: usize) -> u64 {
        self.session
            .archive
            .files
            .get(index)
            .filter(|file| file.has_stream)
            .map_or(0, |file| file.size)
    }

    /// 7z keeps no check value for a password: an encrypted block that
    /// does not decode, or does not match its CRC, was read with the wrong
    /// password, or is damaged.
    fn failure(layout: &BlockLayout, error: ArchiveError) -> ArchiveError {
        match error {
            ArchiveError::InvalidArchive(_) if layout.encrypted => ArchiveError::WrongPassword {
                entry_id: None,
                evidence: PasswordEvidence::Checksum,
            },
            error => error,
        }
    }

    /// Finish file `next`: check its CRC and move to the next file.
    fn end_file(&mut self) -> Result<(), ArchiveError> {
        let file = &self.session.archive.files[self.next];
        let crc = std::mem::replace(&mut self.crc, Hasher::new()).finalize();
        if file.has_stream && file.has_crc && crc != file.crc as u32 {
            return Err(checksum_mismatch());
        }
        self.next += 1;
        self.remaining = self.size(self.next);
        Ok(())
    }

    fn read_next(&mut self, output: &mut [u8]) -> Result<usize, ArchiveError> {
        let wanted = output
            .len()
            .min(usize::try_from(self.remaining).unwrap_or(usize::MAX));
        let count = self
            .cursor
            .decoder
            .read(&mut output[..wanted])
            .map_err(super::decoder_error)?;
        if count == 0 {
            return Err(invalid("truncated entry payload"));
        }
        self.remaining -= count as u64;
        self.crc.update(&output[..count]);
        self.cursor.block_crc.update(&output[..count]);
        Ok(count)
    }

    /// Decode and check every file before `index`, which must not be one
    /// already read.
    pub(super) fn skip_to(&mut self, index: usize) -> Result<(), ArchiveError> {
        let end = index.min(self.layout.end_entry);
        if self.next >= end {
            return Ok(());
        }
        let mut buffer = vec![0; CHUNK_BYTES];
        while self.next < end {
            if self.remaining == 0 {
                self.end_file()
                    .map_err(|error| Self::failure(self.layout, error))?;
            } else {
                self.read_next(&mut buffer)
                    .map_err(|error| Self::failure(self.layout, error))?;
            }
        }
        Ok(())
    }

    /// Read the data of file `index`, after decoding the files before it.
    /// Returns 0 at its end, once its CRC matched.
    pub(super) fn read(&mut self, index: usize, output: &mut [u8]) -> Result<usize, ArchiveError> {
        if self.next > index {
            return Ok(0);
        }
        self.skip_to(index)?;
        if output.is_empty() {
            return Ok(0);
        }
        if self.remaining == 0 {
            self.end_file()
                .map_err(|error| Self::failure(self.layout, error))?;
            return Ok(0);
        }
        self.read_next(output)
            .map_err(|error| Self::failure(self.layout, error))
    }

    /// Decode the files left, then check that the block ends where its
    /// data does and matches its CRC.
    pub(super) fn finish(mut self) -> Result<(), ArchiveError> {
        self.skip_to(self.layout.end_entry)?;
        let layout = self.layout;
        let result = (|| {
            self.cursor.decoder.finish()?;
            let actual = self.cursor.block_crc.finalize();
            if layout.crc.is_some_and(|expected| actual != expected) {
                return Err(invalid("block CRC-32 mismatch"));
            }
            Ok(())
        })();
        result.map_err(|error| Self::failure(layout, error))
    }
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

type Packed<R> = BufReader<io::Take<R>>;

/// The compressed stream of a block: its packed bytes, or what the AES
/// layer decrypts from them, without the padding to the AES block.
pub(super) enum Compressed<R: Read> {
    Plain(Packed<R>),
    Encrypted(Box<BufReader<io::Take<Decrypted<Packed<R>>>>>),
}

impl<R: Read> Compressed<R> {
    /// Whether the method read the whole compressed stream, and the AES
    /// layer then found only its padding before the end of the packed
    /// bytes.
    fn finish(self) -> Result<(), ArchiveError> {
        let short = || invalid("compressed data does not fill the packed block");
        match self {
            Self::Plain(input) => {
                if !input.buffer().is_empty() || input.get_ref().limit() != 0 {
                    return Err(short());
                }
            }
            Self::Encrypted(input) => {
                if !input.buffer().is_empty() || input.get_ref().limit() != 0 {
                    return Err(short());
                }
                let mut decrypted = input.into_inner().into_inner();
                let mut padding = [0; 16];
                let mut count = 0;
                loop {
                    if count == padding.len() {
                        return Err(short());
                    }
                    match decrypted.read(&mut padding[count..]) {
                        Ok(0) => break,
                        Ok(read) => count += read,
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                        Err(error) => return Err(super::decoder_error(error)),
                    }
                }
            }
        }
        Ok(())
    }
}

impl<R: Read> Read for Compressed<R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(reader) => reader.read(output),
            Self::Encrypted(reader) => reader.read(output),
        }
    }
}

impl<R: Read> BufRead for Compressed<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        match self {
            Self::Plain(reader) => reader.fill_buf(),
            Self::Encrypted(reader) => reader.fill_buf(),
        }
    }

    fn consume(&mut self, amount: usize) {
        match self {
            Self::Plain(reader) => reader.consume(amount),
            Self::Encrypted(reader) => reader.consume(amount),
        }
    }
}

/// A block's method over its compressed stream. The BZip2 and Deflate
/// decoders read through the stream's buffer and take only the bytes they
/// use, so the check at the end sees what they left.
pub(super) enum Decoder<R: Read> {
    Stored(Compressed<R>),
    Lzma(Box<LzmaReader<Compressed<R>>>),
    Lzma2(Box<Lzma2Reader<Compressed<R>>>),
    Bzip2(Box<bzip2::bufread::BzDecoder<Compressed<R>>>),
    Deflate(Box<flate2::bufread::DeflateDecoder<Compressed<R>>>),
}

impl<R: Read> Decoder<R> {
    /// The method of `spec` over the packed bytes of `layout`, which start
    /// where `input` is.
    pub(super) fn new(
        spec: &BlockDecoderSpec,
        layout: &BlockLayout,
        input: R,
        password: Option<&Password>,
    ) -> Result<Self, ArchiveError> {
        let packed = BufReader::with_capacity(CHUNK_BYTES, input.take(layout.packed_size));
        let input = match &spec.encryption {
            None => Compressed::Plain(packed),
            Some(encryption) => {
                let password = password.ok_or_else(|| invalid("missing password"))?;
                let decrypted = Decrypted::new(packed, &encryption.properties, password)?;
                Compressed::Encrypted(Box::new(BufReader::with_capacity(
                    CHUNK_BYTES,
                    decrypted.take(encryption.size),
                )))
            }
        };
        Ok(match spec.method {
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
            Method::Bzip2 => Decoder::Bzip2(Box::new(bzip2::bufread::BzDecoder::new(input))),
            Method::Deflate => {
                Decoder::Deflate(Box::new(flate2::bufread::DeflateDecoder::new(input)))
            }
        })
    }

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
            Self::Bzip2(reader) => reader.into_inner(),
            Self::Deflate(reader) => reader.into_inner(),
        };
        input.finish()
    }
}

impl<R: Read> Read for Decoder<R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Stored(reader) => reader.read(output),
            Self::Lzma(reader) => reader.read(output),
            Self::Lzma2(reader) => reader.read(output),
            Self::Bzip2(reader) => reader.read(output),
            Self::Deflate(reader) => reader.read(output),
        }
    }
}

// Charge decoded work upstream of BCJ's fixed-size lookahead buffer. The
// counter survives a cursor restart and counts even discarded lookahead.
struct BudgetedDecoder {
    decoder: Decoder<SharedInput>,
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
            Some(Filter::Arm) => Self::Bcj(Box::new(BcjReader::new_arm(decoder, 0))),
            Some(Filter::ArmThumb) => Self::Bcj(Box::new(BcjReader::new_arm_thumb(decoder, 0))),
            Some(Filter::Arm64) => Self::Bcj(Box::new(BcjReader::new_arm64(decoder, 0))),
            Some(Filter::PowerPc) => Self::Bcj(Box::new(BcjReader::new_ppc(decoder, 0))),
            Some(Filter::Sparc) => Self::Bcj(Box::new(BcjReader::new_sparc(decoder, 0))),
            Some(Filter::Ia64) => Self::Bcj(Box::new(BcjReader::new_ia64(decoder, 0))),
            Some(Filter::RiscV) => Self::Bcj(Box::new(BcjReader::new_riscv(decoder, 0))),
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
    /// The data of an entry before `next_entry` does not match its CRC. The
    /// decoder goes on, and what it gives after that can be wrong too, so
    /// only an entry with a CRC of its own can be trusted.
    damaged: bool,
}

impl Cursor {
    fn start(
        block_index: usize,
        layout: &BlockLayout,
        input: &SharedInput,
        decoded_remaining: &Rc<Cell<u64>>,
        memory: DecoderMemory,
        password: Option<&Password>,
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
        let decoder = Decoder::new(&spec, layout, input.clone(), password)?;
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
            damaged: false,
        })
    }
}

struct Entries<'a> {
    session: &'a Session,
    /// The session's password as 7z derives keys from it, for encrypted
    /// blocks.
    key: Option<Password>,
    /// Encrypted data matched its checksum with the key. 7z keeps no check
    /// value for a password, so before that, data that does not match says
    /// that the password is wrong or that the data is damaged. After it, the
    /// data is damaged.
    key_fits: bool,
    /// The last block with data that matched. The files of a block have one
    /// password, and another block can have another.
    fitting_block: Option<usize>,
    binding: Binding<'a>,
    input: SharedInput,
    cursor: Option<Cursor>,
    limits: StreamLimits,
    totals: StreamTotals,
    decoded: u64,
    decoded_remaining: Rc<Cell<u64>>,
    failure: Option<ArchiveError>,
    // The block whose decoder stopped at damage. The entries after it cannot
    // be read, and nothing decodes the start of the block again for each.
    damaged_block: Option<usize>,
    /// The last entry ended a block with damaged data before it.
    ended_damaged: bool,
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
        record_password: bool,
    ) -> Result<(StreamedEntry, bool), ArchiveError> {
        self.check()?;
        self.ended_damaged = false;
        self.session
            .check_entry_with_key(EntryAccess::Extract, id, || self.key.is_some())?;
        let (index, entry) = self.session.entry(id)?;
        self.selection_fits(
            self.totals.entries.saturating_add(1),
            self.totals.bytes_written.saturating_add(entry.size),
        )?;
        if entry.size > self.limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded("7z entry bytes".into()));
        }
        let before = self.totals.bytes_written;
        let (verified, block_checked) = if entry.has_stream {
            let block = self.session.archive.stream_map.file_block_index[index]
                .ok_or_else(|| invalid("entry has no compression block"))?;
            let layout = &self.session.blocks[block];
            if self.damaged_block == Some(block) {
                return Err(if self.in_doubt(layout) {
                    wrong_password(id)
                } else {
                    unsupported(AFTER_DAMAGE)
                });
            }
            let (verified, block_checked) = self
                .copy_from_block(id, index, entry, block, sink, progress)
                .map_err(|error| match error {
                    ArchiveError::InvalidArchive(_) if self.in_doubt(layout) => wrong_password(id),
                    ArchiveError::InvalidArchive(reason)
                        if layout.encrypted && self.fitting_block != Some(block) =>
                    {
                        ArchiveError::InvalidArchive(format!(
                            "{reason}, or the file has a password of its own"
                        ))
                    }
                    error => error,
                })?;
            if layout.encrypted && verified && record_password {
                self.session.password_proven();
            }
            (verified, block_checked)
        } else {
            (true, false)
        };
        self.totals.entries += 1;
        Ok((
            StreamedEntry {
                entry_id: id,
                bytes_written: self.totals.bytes_written - before,
                crc32_verified: verified,
            },
            block_checked,
        ))
    }

    /// Whether data of `layout` that does not match can come from a wrong
    /// password.
    fn in_doubt(&self, layout: &BlockLayout) -> bool {
        layout.encrypted && !self.key_fits
    }

    /// Copy the entry at `index` of `block` to `sink`, decoding the entries
    /// before it in the block first. Reports CRC evidence for the entry and
    /// for the entire block separately.
    fn copy_from_block(
        &mut self,
        id: EntryId,
        index: usize,
        entry: &SevenZipEntry,
        block: usize,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<(bool, bool), ArchiveError> {
        let before = self.totals.bytes_written;
        let layout = &self.session.blocks[block];
        let mut cursor = match self.cursor.take() {
            Some(cursor) if cursor.block == block && cursor.next_entry <= index => cursor,
            _ => Cursor::start(
                block,
                layout,
                &self.input,
                &self.decoded_remaining,
                self.limits.decoder_memory,
                self.key.as_ref(),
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
            if !read? {
                if self.in_doubt(layout) {
                    return Err(checksum_mismatch());
                }
                cursor.damaged = true;
            }
        }
        cursor.next_entry = index;
        if cursor.damaged && !entry.has_crc {
            self.cursor = Some(cursor);
            return Err(unsupported(&format!(
                "{AFTER_DAMAGE}, and it has no checksum of its own"
            )));
        }
        let discarded = self.totals.bytes_discarded;
        let matches = self.read_member(&mut cursor, entry, |chunk, total| {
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
        if !matches {
            // The whole entry was decoded, so the decoder is where the next
            // one starts. With a wrong password, nothing after it is right.
            if !self.in_doubt(layout) && cursor.next_entry < layout.end_entry {
                cursor.damaged = true;
                self.cursor = Some(cursor);
            }
            return Err(checksum_mismatch());
        }
        if cursor.next_entry == layout.end_entry {
            self.check()?;
            let end = cursor.decoder.finish();
            if cursor.damaged && matches!(end, Ok(()) | Err(ArchiveError::InvalidArchive(_))) {
                // The CRC of the block is about the damaged entries too, and
                // this one has its own.
                self.ended_damaged = true;
                return Ok((true, false));
            }
            end?;
            let actual = cursor.block_crc.finalize();
            if layout.crc.is_some_and(|expected| actual != expected) {
                return Err(invalid("block CRC-32 mismatch"));
            }
            Ok((
                entry.has_crc || (layout.first_entry == index && layout.crc.is_some()),
                layout.crc.is_some(),
            ))
        } else {
            self.cursor = Some(cursor);
            Ok((entry.has_crc, false))
        }
    }

    /// Decode all of `entry`, which is where the decoder is. Returns whether
    /// its data matches its CRC, if it has one.
    fn read_member(
        &mut self,
        cursor: &mut Cursor,
        entry: &SevenZipEntry,
        mut output: impl FnMut(&[u8], &mut u64) -> Result<(), ArchiveError>,
    ) -> Result<bool, ArchiveError> {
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
        let matches = !entry.has_crc || crc.finalize() == entry.crc as u32;
        if matches && entry.has_crc && entry.size > 0 && self.session.blocks[cursor.block].encrypted
        {
            self.key_fits = true;
            self.fitting_block = Some(cursor.block);
        }
        Ok(matches)
    }
}

fn checksum_mismatch() -> ArchiveError {
    invalid("entry CRC-32 mismatch")
}

/// The answer for an encrypted entry that did not decode with the
/// session's password.
fn wrong_password(id: EntryId) -> ArchiveError {
    ArchiveError::WrongPassword {
        entry_id: Some(id),
        evidence: PasswordEvidence::Checksum,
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
        if kind(self.session.entry(id)?.1) == EntryKind::Symlink {
            let error = unsupported("a link is not written as a file");
            self.failure = Some(error.clone());
            return Err(error);
        }
        self.verify_entry(id, sink, progress)
    }

    fn verify_entry(
        &mut self,
        id: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        let result = self.copy(id, sink, progress, true).map(|(entry, _)| entry);
        if matches!(
            &result,
            Err(ArchiveError::InvalidArchive(_) | ArchiveError::WrongPassword { .. })
        ) && self.cursor.is_none()
        {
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
            Some(
                ArchiveError::InvalidArchive(_)
                    | ArchiveError::Unsupported(_)
                    | ArchiveError::WrongPassword { .. }
            )
        ) {
            // The decoder is kept if it can go on: see `copy_from_block`.
            self.failure = None;
            true
        } else {
            false
        }
    }

    fn block_is_damaged(&self) -> bool {
        self.ended_damaged
    }

    fn totals(&self) -> StreamTotals {
        StreamTotals {
            bytes_read: self.input.reader.borrow().bytes_read(),
            ..self.totals
        }
    }

    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        if self.session.set.is_some() {
            let file = self.session.identity.as_file();
            return Ok(DownloadMark::read(file, &self.session.path)?);
        }
        Ok(DownloadMark::read(
            self.input.reader.borrow().one_file()?,
            &self.session.path,
        )?)
    }

    fn finish(mut self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        self.check()?;
        self.cursor = None;
        self.input.finish(self.session, self.binding)?;
        Ok(self.totals())
    }
}
