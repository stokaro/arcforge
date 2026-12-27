//! An opened WIM: previews, extraction and testing. Every read compares the
//! SHA-1 the image records for the data.

use std::cell::Cell;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use same_file::Handle;
use sha2::{Digest, Sha256};

use super::super::cab::bytes::host_cabinet;
use super::super::placement::SkipReason;
use super::super::registry::{ArchiveSession, EntryAccess, WrittenArchive};
use super::super::source::{HostFile, Parts};
use super::super::write_budget::WriteBudget;
use super::super::{
    ArchiveCapability, ArchiveEdits, ArchiveEntry, ArchiveError, ArchiveLimits, ArchiveStream,
    CancellationToken, DownloadMark, EntryId, EntryKind, EntryStream, FilenamePolicy, FormatDetail,
    MissingSource, OpenPhase, OpenProgress, OpenProgressSink, ProviderMetadataProperties,
    Publication, ReviewRewrite, RewriteMetadataPreview, StreamLimits, StreamProgress, StreamTotals,
    StreamedEntry, WorkProgressSink, ZipReplacementMetadata, ZipReplacementPermissions,
};
use super::blobs::Sha1Hash;
use super::listing::{Listing, link_target, missing};
use super::metadata::{Dentry, READ_ONLY};
use super::resource::{Control, Decoding};
use super::rewrite;
use super::set::{Blob, Place, WimSet};
use super::write::mismatch;
use super::xml::ImageXml;

#[derive(Debug)]
pub(super) struct WimSession {
    pub path: PathBuf,
    /// A handle on the file the user opened, for its download mark.
    pub file: Mutex<File>,
    pub set: WimSet,
    pub listing: Listing,
    /// The kind of each entry, in ID order.
    pub kinds: Vec<EntryKind>,
    /// The parts of a split image, which reopen through the resolver.
    pub parts: Option<Arc<Parts>>,
    /// The files whose data is not in the parts that are open.
    pub missing: u64,
    pub opened_read: u64,
    /// The file is the one the user opened, whole, so a save can replace it.
    pub whole_file: bool,
    pub xml: ImageXml,
    pub revision: String,
    pub facts: Vec<FormatDetail>,
    pub checks: Vec<String>,
    pub damage: Option<String>,
}

/// A failure, and whether it is in the entry's own data, so that others can
/// still be read.
struct Failed {
    error: ArchiveError,
    entry: bool,
}

impl Failed {
    fn entry(error: ArchiveError) -> Self {
        let entry = matches!(
            error,
            ArchiveError::InvalidArchive(_)
                | ArchiveError::Unsupported(_)
                | ArchiveError::MissingSidecar { .. }
        );
        Self { error, entry }
    }
}

impl From<ArchiveError> for Failed {
    fn from(error: ArchiveError) -> Self {
        Self {
            error,
            entry: false,
        }
    }
}

/// The limits of one read.
pub(super) struct Budget {
    pub max_read: u64,
    pub read_limit: &'static str,
    pub deadline: Option<Instant>,
    pub time_limit: &'static str,
    pub cancel: CancellationToken,
}

impl Budget {
    pub(super) fn control<'c>(self) -> Control<'c> {
        Box::new(move |read| {
            self.cancel.check()?;
            if self
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
            {
                return Err(ArchiveError::LimitExceeded(self.time_limit.into()));
            }
            if read > self.max_read {
                return Err(ArchiveError::LimitExceeded(self.read_limit.into()));
            }
            Ok(())
        })
    }
}

impl WimSession {
    fn dentry(&self, id: EntryId) -> Result<Option<&Dentry>, ArchiveError> {
        Ok(self.listing.dentry(self.listing.node(id)?))
    }

    fn kind(&self, id: EntryId) -> Result<EntryKind, ArchiveError> {
        usize::try_from(id)
            .ok()
            .and_then(|index| self.kinds.get(index))
            .copied()
            .ok_or(ArchiveError::EntryNotFound(id))
    }

    /// The data of an entry, or `None` when it has none.
    fn blob(&self, id: EntryId) -> Result<Option<&Blob>, ArchiveError> {
        let Some(hash) = self.dentry(id)?.and_then(Dentry::data) else {
            return Ok(None);
        };
        match self.set.find(&hash) {
            Some(index) => Ok(Some(&self.set.blobs[index])),
            None => Err(ArchiveError::Unsupported(missing(&self.set, &hash))),
        }
    }

    /// The bytes a read of the entry writes, when that is known.
    fn size(&self, id: EntryId) -> Result<u64, ArchiveError> {
        Ok(self.blob(id)?.map_or(0, |blob| blob.size))
    }

    pub(super) fn check_unchanged(&self) -> Result<(), ArchiveError> {
        match &self.parts {
            Some(parts) => parts.check_unchanged(),
            None => self.set.check_unchanged(),
        }
    }

    /// Read the data named `hash` back and compare its size and content.
    pub(super) fn verify_data(
        &self,
        hash: &Sha1Hash,
        size: u64,
        sha256: &[u8; 32],
        budget: &WriteBudget,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let blob = self
            .set
            .find(hash)
            .map(|index| &self.set.blobs[index])
            .filter(|blob| blob.size == size)
            .ok_or_else(|| mismatch("the size of a file"))?;
        let mut decoding = Decoding::new(Box::new(|_| {
            cancel.check()?;
            budget.check()
        }));
        let mut read = Sha256::new();
        self.set
            .copy(&mut decoding, blob, &mut |_| {}, &mut |data| {
                read.update(data);
                Ok(())
            })?;
        if <[u8; 32]>::from(read.finalize()) == *sha256 {
            Ok(())
        } else {
            Err(mismatch("the content of a file"))
        }
    }

    /// Read from `file`, which is this one under its published name `path`.
    pub(super) fn rebind(
        &mut self,
        path: &Path,
        file: File,
        budget: &WriteBudget,
    ) -> Result<Arc<HostFile>, ArchiveError> {
        let host = Arc::new(HostFile::from_open(
            path.to_owned(),
            file.try_clone()?,
            None,
            false,
        )?);
        self.set.parts[0].file = host_cabinet(
            host.clone(),
            budget.meter().counter(),
            &super::file_name(path),
        );
        self.file = Mutex::new(file);
        path.clone_into(&mut self.path);
        Ok(host)
    }

    /// Copy what the entry holds to `sink`: a file's data, or a link's target
    /// as text. Returns the bytes written.
    fn copy(
        &self,
        decoding: &mut Decoding<'_>,
        id: EntryId,
        passed: &mut dyn FnMut(u64),
        sink: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<u64, Failed> {
        let kind = self.kind(id).map_err(Failed::entry)?;
        let Some(dentry) = self.dentry(id).map_err(Failed::entry)? else {
            return Ok(0);
        };
        let Some(blob) = self.blob(id).map_err(Failed::entry)? else {
            return Ok(0);
        };
        let (EntryKind::Symlink, Some(tag)) = (kind, dentry.reparse) else {
            self.set
                .copy(decoding, blob, passed, sink)
                .map_err(Failed::entry)?;
            return Ok(blob.size);
        };
        let mut data = Vec::new();
        self.set
            .copy(decoding, blob, passed, &mut |bytes| {
                // Windows keeps at most 16 KiB in a reparse point.
                if data.len() + bytes.len() > 16 * 1024 {
                    return Err(ArchiveError::InvalidArchive(
                        "the link has more data than a reparse point holds".into(),
                    ));
                }
                data.extend_from_slice(bytes);
                Ok(())
            })
            .map_err(Failed::entry)?;
        let target = link_target(tag, &data).ok_or_else(|| {
            Failed::entry(ArchiveError::InvalidArchive(
                "the link's reparse data names no target".into(),
            ))
        })?;
        sink(target.text.as_bytes())?;
        Ok(target.text.len() as u64)
    }

    /// Read the alternate data streams of an entry, which nothing extracts,
    /// to compare their hashes.
    fn check_streams(&self, decoding: &mut Decoding<'_>, id: EntryId) -> Result<(), Failed> {
        let Some(dentry) = self.dentry(id).map_err(Failed::entry)? else {
            return Ok(());
        };
        for stream in dentry.named_streams() {
            if stream.hash == super::blobs::NO_HASH {
                continue;
            }
            let name = String::from_utf16_lossy(&stream.name);
            let about = |problem: String| {
                format!("the alternate data stream “{name}” cannot be read: {problem}")
            };
            let Some(index) = self.set.find(&stream.hash) else {
                let problem = about(missing(&self.set, &stream.hash));
                return Err(Failed::entry(ArchiveError::Unsupported(problem)));
            };
            match self
                .set
                .copy(decoding, &self.set.blobs[index], &mut |_| {}, &mut |_| {
                    Ok(())
                }) {
                Ok(()) => {}
                Err(ArchiveError::InvalidArchive(problem)) => {
                    return Err(Failed::entry(ArchiveError::InvalidArchive(about(problem))));
                }
                Err(error) => return Err(Failed::entry(error)),
            }
        }
        Ok(())
    }
}

impl ArchiveSession for WimSession {
    fn matches_host_file(&self, file: &HostFile) -> bool {
        self.file
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .try_clone()
            .and_then(Handle::from_file)
            .is_ok_and(|handle| file.matches_handle(&handle))
    }

    fn check_rename(&self, entry: EntryId, name: &str) -> Result<(), ArchiveError> {
        rewrite::check_rename(self, entry, name)
    }

    fn check_new_entries(&self, folder: &str) -> Result<(), ArchiveError> {
        rewrite::check_new_entries(self, folder)
    }

    fn check_deletion(&self, entry: EntryId) -> Result<(), ArchiveError> {
        rewrite::check_deletion(self, entry)
    }

    fn disabled_reason(&self, capability: ArchiveCapability) -> Option<String> {
        rewrite::EDITING
            .contains(&capability)
            .then(|| self.edit_blocker())
            .flatten()
            .map(|reason| format!("this WIM cannot be edited: {reason}"))
    }

    /// The ZIP write profile does not cover this save.
    fn save_limits(&self, _profile: &StreamLimits) -> StreamLimits {
        StreamLimits::user_started()
    }

    /// A file that replaces another takes over its attributes.
    fn preview_replacement_metadata(
        &self,
        entry: EntryId,
        _edits: ArchiveEdits<'_>,
        _mode: u32,
    ) -> Result<ZipReplacementMetadata, ArchiveError> {
        let read_only = self
            .dentry(entry)?
            .is_some_and(|dentry| dentry.attributes & READ_ONLY != 0);
        Ok(ZipReplacementMetadata {
            permissions: ZipReplacementPermissions::ReadOnlyFlag { read_only },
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
        rewrite::preview(self, policy, edits, destination, publication, cancel)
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
        rewrite::save(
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

    fn source_length(&self) -> Option<u64> {
        (self.set.parts.len() > 1).then(|| self.set.parts.iter().map(|part| part.file.len()).sum())
    }

    fn volume_files(&self) -> Vec<PathBuf> {
        match &self.parts {
            Some(parts) if self.set.parts.len() > 1 => {
                // In the order of the parts, whichever was selected.
                let mut files: Vec<PathBuf> = parts
                    .files()
                    .iter()
                    .map(|file| file.path().to_owned())
                    .collect();
                files.sort_by_key(|path| {
                    let name = path.file_name().map(|name| name.to_string_lossy());
                    self.set
                        .parts
                        .iter()
                        .position(|part| name.as_deref() == Some(part.file.name()))
                });
                files
            }
            _ => Vec::new(),
        }
    }

    fn reinterpret(
        &self,
        _policy: &FilenamePolicy,
        _cancel: &CancellationToken,
        _progress: &OpenProgressSink,
    ) -> Result<Vec<ArchiveEntry>, ArchiveError> {
        Err(ArchiveError::Unsupported(
            "WIM names are Unicode, so no encoding applies".into(),
        ))
    }

    fn bytes_read_opening(&self) -> Option<u64> {
        Some(self.opened_read)
    }

    /// Data in a solid resource needs the whole chunk around it decoded: that
    /// must fit what an automatic preview reads and decodes.
    fn preview_within(&self, entry: EntryId, limits: &ArchiveLimits) -> bool {
        let Ok(Some(blob)) = self.blob(entry) else {
            return true;
        };
        if limits
            .decoder_memory
            .check(self.set.decoder_memory(blob))
            .is_err()
        {
            return false;
        }
        match blob.place {
            Place::Own { .. } => true,
            Place::Solid { .. } => {
                let (stored, decoded) = self.set.solid_cost(blob);
                stored <= limits.max_preview_compressed_bytes
                    && decoded <= limits.max_preview_bytes.max(DECODED_FOR_PREVIEW)
            }
        }
    }

    fn solid_group(&self, entry: EntryId) -> Option<u64> {
        let blob = self.blob(entry).ok()??;
        match blob.place {
            Place::Own { .. } => None,
            Place::Solid { part, .. } => Some(part as u64),
        }
    }

    fn later_entries_replace(&self) -> bool {
        false
    }

    fn extraction_skip(&self, entry: EntryId) -> Option<SkipReason> {
        (self.kind(entry).ok()? == EntryKind::Special).then_some(SkipReason::UnknownType)
    }

    fn damage(&self) -> Option<String> {
        self.damage.clone()
    }

    fn checks(&self) -> Vec<String> {
        self.checks.clone()
    }

    fn metadata_properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            volume_count: entry.is_none().then_some(self.set.parts.len() as u32),
            decoded_comment: None,
            comment_encoding: None,
            format_details: match entry {
                None => {
                    let mut details = self.facts.clone();
                    details.push(FormatDetail::new("Checks", self.checks.join(" ")));
                    details
                }
                Some(id) => self.listing.details(&self.set, id),
            },
        }
    }

    fn verify_metadata(
        &self,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        self.check_unchanged()
    }

    /// An extraction and a test read on after a file whose data is not there. For one
    /// that the user wants to see, the error names what can be chosen.
    fn check_entry(&self, access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        self.kind(id)?;
        match self.blob(id) {
            Err(_) if access == EntryAccess::Preview && self.missing_source().is_some() => {
                Err(self.set.needs_base())
            }
            _ => Ok(()),
        }
    }

    fn missing_source(&self) -> Option<MissingSource> {
        // Without parts, the WIM is inside another file, where nothing can be chosen.
        (self.missing > 0 && self.parts.is_some()).then(|| MissingSource {
            files: self.missing,
            error: self.set.needs_base(),
        })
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
        let size = self.size(entry)?;
        if size > limits.max_preview_bytes {
            return Err(ArchiveError::LimitExceeded(format!(
                "entry needs {size} bytes; whole-entry preview limit is {} bytes",
                limits.max_preview_bytes
            )));
        }
        if let Some(blob) = self.blob(entry)? {
            limits.decoder_memory.check(self.set.decoder_memory(blob))?;
        }
        let mut decoding = Decoding::new(
            Budget {
                max_read: limits.max_read_bytes,
                read_limit: "preview input bytes",
                deadline: Instant::now().checked_add(limits.operation_timeout),
                time_limit: "preview time",
                cancel: cancel.clone(),
            }
            .control(),
        );
        let mut bytes = Vec::new();
        self.copy(&mut decoding, entry, &mut |_| {}, &mut |chunk| {
            bytes.extend_from_slice(chunk);
            progress.report(OpenProgress::bytes(
                OpenPhase::Copying,
                bytes.len() as u64,
                Some(size),
            ));
            Ok(())
        })
        .map_err(|failed| failed.error)?;
        cancel.check()?;
        self.check_unchanged()?;
        Ok(bytes)
    }

    fn preview_checks_data(&self) -> bool {
        true
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        cancel.check()?;
        let started = Instant::now();
        let decoding = Decoding::new(
            Budget {
                max_read: limits.max_read_bytes,
                read_limit: "entry input bytes",
                deadline: limits.deadline(started),
                time_limit: "extraction time",
                cancel: cancel.clone(),
            }
            .control(),
        );
        Ok(Box::new(WimEntries {
            session: self,
            limits: limits.clone(),
            cancel: cancel.clone(),
            started,
            totals: StreamTotals::default(),
            failure: None,
            decoding,
            entry_error: false,
        }))
    }
}

/// What an automatic preview decodes to reach an entry in solid data: the
/// chunks wimlib and DISM use for anything but an ESD file.
const DECODED_FOR_PREVIEW: u64 = 1024 * 1024;

struct WimEntries<'a> {
    session: &'a WimSession,
    limits: StreamLimits,
    cancel: CancellationToken,
    started: Instant,
    totals: StreamTotals,
    failure: Option<ArchiveError>,
    decoding: Decoding<'a>,
    /// The last failure was in an entry's own data.
    entry_error: bool,
}

impl WimEntries<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        self.cancel.check()?;
        if self.started.elapsed() >= self.limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded("extraction time".into()));
        }
        Ok(())
    }

    fn size_fits(&self, size: u64) -> Result<(), ArchiveError> {
        if size > self.limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded(
                "per-entry streamed output bytes".into(),
            ));
        }
        if self
            .totals
            .bytes_written
            .checked_add(size)
            .is_none_or(|total| total > self.limits.max_total_bytes)
        {
            return Err(ArchiveError::LimitExceeded(
                "cumulative streamed output bytes".into(),
            ));
        }
        Ok(())
    }

    fn read(
        &mut self,
        entry: EntryId,
        streams: bool,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.entry_error = false;
        let result = self.read_entry(entry, streams, sink, progress);
        result.map_err(|failed| {
            if failed.entry {
                self.entry_error = true;
            } else {
                self.failure = Some(failed.error.clone());
            }
            failed.error
        })
    }

    fn read_entry(
        &mut self,
        entry: EntryId,
        streams: bool,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, Failed> {
        self.check()?;
        if self.totals.entries >= self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("streamed entry count".into()).into());
        }
        // Test can name the base WIM. Extraction skips absent data and
        // continues with the entries that the delta contains.
        let size = self.session.size(entry).map_err(|error| {
            if streams
                && matches!(error, ArchiveError::Unsupported(_))
                && let Some(missing) = self.session.missing_source()
            {
                return Failed::entry(missing.error);
            }
            Failed::entry(error)
        })?;
        self.size_fits(size)?;
        let before = self.totals.bytes_written;
        let discarded_before = self.totals.bytes_discarded;
        let discarded = Cell::new(0);
        let mut written = 0;
        let mut result = self.session.copy(
            &mut self.decoding,
            entry,
            &mut |passed| discarded.set(discarded.get() + passed),
            &mut |chunk| {
                sink.write_all(chunk).map_err(ArchiveError::from)?;
                written += chunk.len() as u64;
                progress(StreamProgress {
                    entry_id: entry,
                    bytes_discarded: discarded_before + discarded.get(),
                    entry_bytes_written: written,
                    total_bytes_written: before + written,
                    entry_size: size,
                });
                Ok(())
            },
        );
        if streams && result.is_ok() {
            result = self
                .session
                .check_streams(&mut self.decoding, entry)
                .map(|()| written);
        }
        self.totals.bytes_discarded = discarded_before + discarded.get();
        self.totals.bytes_written += written;
        self.totals.bytes_read = self.decoding.bytes_read();
        let bytes_written = result?;
        self.totals.entries += 1;
        Ok(StreamedEntry {
            entry_id: entry,
            bytes_written,
            // The SHA-1 of the data matched.
            crc32_verified: true,
        })
    }
}

impl EntryStream for WimEntries<'_> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        let result = (|| {
            self.check()?;
            let mut count = 0_u64;
            let mut total = 0_u64;
            let mut memory = 0_u64;
            for id in entries {
                count += 1;
                // Data that is not there fails its entry when it is read.
                if let Ok(Some(blob)) = self.session.blob(id) {
                    total = total.saturating_add(blob.size);
                    memory = memory.max(self.session.set.decoder_memory(blob));
                }
            }
            if count > self.limits.max_entries {
                return Err(ArchiveError::LimitExceeded("extraction entries".into()));
            }
            if total > self.limits.max_total_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "cumulative streamed output bytes".into(),
                ));
            }
            self.limits.decoder_memory.check(memory)
        })();
        if let Err(error) = &result {
            self.failure = Some(error.clone());
        }
        result
    }

    fn copy_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.read(entry, false, sink, progress)
    }

    /// As [`Self::copy_entry`], and compares the alternate data streams too.
    fn verify_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.read(entry, true, sink, progress)
    }

    fn resume_after_entry_error(&mut self) -> bool {
        self.entry_error && self.failure.is_none()
    }

    fn totals(&self) -> StreamTotals {
        self.totals
    }

    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        let file = self
            .session
            .file
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Ok(DownloadMark::read(&file, &self.session.path)?)
    }

    fn finish(mut self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        self.check()?;
        self.totals.bytes_read = self.decoding.bytes_read();
        self.session.check_unchanged()?;
        Ok(self.totals)
    }
}
