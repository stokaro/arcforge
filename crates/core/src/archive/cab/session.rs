//! An opened cabinet or cabinet set: previews, extraction and testing.
//!
//! Files asked for in the order of their folder are read in one pass over
//! it; a file before the current position starts the folder again, as a
//! compressed folder can only be decoded from its start.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use super::super::extraction::damaged::unread;
use super::super::registry::{ArchiveSession, EntryAccess};
use super::super::source::Parts;
use super::super::{
    ArchiveEntry, ArchiveError, ArchiveLimits, ArchiveStream, CancellationToken, DownloadMark,
    EntryId, EntryStream, FilenamePolicy, FormatDetail, OpenPhase, OpenProgress, OpenProgressSink,
    ProviderMetadataProperties, StreamLimits, StreamProgress, StreamTotals, StreamedEntry,
};
use super::decode::FolderReader;
use super::format::Method;
use super::listing::{entries, file_details};
use super::set::{CabinetSet, SetFile};

#[derive(Debug)]
pub(super) struct CabSession {
    pub path: PathBuf,
    /// A handle on the file the user opened, for its download mark.
    pub file: Mutex<File>,
    pub set: CabinetSet,
    /// The files of a set, which reopen through the resolver.
    pub parts: Option<Arc<Parts>>,
    pub opened_read: u64,
    pub facts: Vec<FormatDetail>,
    pub checks: Vec<String>,
    pub damage: Option<String>,
    pub unlisted: Option<String>,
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
            ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_)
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

/// What reading an entry's data showed.
struct Copied {
    bytes: u64,
    verified: bool,
}

/// The limits of one pass.
struct Budget {
    max_read: u64,
    read_limit: &'static str,
    deadline: Option<Instant>,
    time_limit: &'static str,
    cancel: CancellationToken,
}

impl CabSession {
    fn file(&self, id: EntryId) -> Result<&SetFile, ArchiveError> {
        usize::try_from(id)
            .ok()
            .and_then(|index| self.set.files.get(index))
            .ok_or(ArchiveError::EntryNotFound(id))
    }

    pub(super) fn check_unchanged(&self) -> Result<(), ArchiveError> {
        match &self.parts {
            Some(parts) => parts.check_unchanged(),
            None => self.set.check_unchanged(),
        }
    }

    fn pass(&self, budget: Budget) -> Pass<'_> {
        Pass {
            session: self,
            budget,
            retired: 0,
            current: None,
            damage: HashMap::new(),
        }
    }
}

/// The error for a file that cannot be read, of the kind its reason is.
fn refusal(set: &CabinetSet, file: &SetFile, problem: &str) -> ArchiveError {
    if set.folders[file.folder].method.unsupported().is_some() {
        ArchiveError::Unsupported(problem.to_owned())
    } else {
        ArchiveError::InvalidArchive(problem.to_owned())
    }
}

/// One pass over the set's folders.
struct Pass<'a> {
    session: &'a CabSession,
    budget: Budget,
    /// Bytes read by readers that are closed.
    retired: u64,
    current: Option<(usize, FolderReader<'a>)>,
    /// Where a compressed folder stopped decoding, and why: files after it
    /// fail at once instead of decoding the folder again.
    damage: HashMap<usize, (u64, ArchiveError)>,
}

type Sink<'s> = &'s mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>;

impl<'a> Pass<'a> {
    fn bytes_read(&self) -> u64 {
        self.retired
            + self
                .current
                .as_ref()
                .map_or(0, |(_, reader)| reader.bytes_read())
    }

    fn retire(&mut self) {
        if let Some((_, reader)) = self.current.take() {
            self.retired += reader.bytes_read();
        }
    }

    /// A reader of `folder` at or before `offset`.
    fn reader(
        &mut self,
        folder: usize,
        offset: u64,
    ) -> Result<&mut FolderReader<'a>, ArchiveError> {
        let usable = matches!(
            &self.current,
            Some((current, reader)) if *current == folder && reader.position() <= offset
        );
        if !usable {
            self.retire();
            let base = self.retired;
            let cancel = self.budget.cancel.clone();
            let (max_read, read_limit) = (self.budget.max_read, self.budget.read_limit);
            let (deadline, time_limit) = (self.budget.deadline, self.budget.time_limit);
            let control = Box::new(move |read: u64| {
                cancel.check()?;
                if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                    return Err(ArchiveError::LimitExceeded(time_limit.into()));
                }
                if base.saturating_add(read) > max_read {
                    return Err(ArchiveError::LimitExceeded(read_limit.into()));
                }
                Ok(())
            });
            let reader = FolderReader::new(&self.session.set, folder, offset, control)?;
            self.current = Some((folder, reader));
        }
        Ok(&mut self.current.as_mut().expect("set above").1)
    }

    /// Copy a file's data to `sink`. `passed` hears how far the folder
    /// has been decoded to reach the file.
    fn copy(
        &mut self,
        file: &SetFile,
        passed: &mut dyn FnMut(u64),
        sink: Sink<'_>,
    ) -> Result<Copied, Failed> {
        let session: &'a CabSession = self.session;
        let set = &session.set;
        if let Some(problem) = &file.problem {
            return Err(Failed::entry(refusal(set, file, problem)));
        }
        let size = u64::from(file.record.size);
        if size == 0 {
            return Ok(Copied {
                bytes: 0,
                verified: true,
            });
        }
        if let Some((at, error)) = self.damage.get(&file.folder)
            && file.end() > *at
        {
            return Err(Failed {
                error: error.clone(),
                entry: true,
            });
        }
        let offset = u64::from(file.record.offset);
        let folder = file.folder;
        let reader = self.reader(folder, offset).map_err(Failed::entry)?;
        let start = reader.position();
        let result = reader
            .skip_to(offset, &mut |at| passed(at - start))
            .and_then(|()| reader.copy(size, sink));
        match result {
            Ok(bytes) => Ok(Copied {
                bytes,
                verified: reader.all_checked(),
            }),
            Err(error @ ArchiveError::InvalidArchive(_)) => {
                // Damaged data fails the files from there on in a
                // compressed folder; the files before it can still be read.
                let position = reader.position();
                if set.folders[folder].method != Method::Stored {
                    self.damage.insert(folder, (position, error.clone()));
                }
                self.retire();
                Err(Failed::entry(error))
            }
            Err(error) => Err(error.into()),
        }
    }

    /// End the pass. Damage it found has failed the files it reached, so
    /// it does not fail the pass too.
    fn finish(&mut self) {
        self.retire();
    }
}

impl ArchiveSession for CabSession {
    fn source_length(&self) -> Option<u64> {
        (self.set.cabinets.len() > 1).then(|| {
            self.set
                .cabinets
                .iter()
                .map(|cabinet| cabinet.file.len())
                .sum()
        })
    }

    fn volume_files(&self) -> Vec<PathBuf> {
        match &self.parts {
            Some(parts) if self.set.cabinets.len() > 1 => parts
                .files()
                .iter()
                .map(|file| file.path().to_owned())
                .collect(),
            _ => Vec::new(),
        }
    }

    fn reinterpret(
        &self,
        policy: &FilenamePolicy,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<ArchiveEntry>, ArchiveError> {
        policy.validate().map_err(ArchiveError::Unsupported)?;
        entries(&self.set, policy, (cancel, progress))
    }

    fn bytes_read_opening(&self) -> Option<u64> {
        Some(self.opened_read)
    }

    /// A file in a stored folder reads only its own blocks. One in a
    /// compressed folder needs the folder decoded up to it: like the files
    /// before a solid RAR file, that must fit the preview output limit, the
    /// stored bytes, estimated from the folder's ratio, its read limit, and
    /// the decoder its memory limit.
    fn preview_within(&self, entry: EntryId, limits: &ArchiveLimits) -> bool {
        let Ok(file) = self.file(entry) else {
            return true;
        };
        let folder = &self.set.folders[file.folder];
        if folder.method == Method::Stored {
            return true;
        }
        let packed: u64 = folder
            .pieces
            .iter()
            .map(|piece| u64::from(piece.piece.packed))
            .sum();
        let compressed =
            (u128::from(file.end()) * u128::from(packed)).div_ceil(u128::from(folder.size.max(1)));
        u64::from(file.record.offset) <= limits.max_preview_bytes
            && compressed <= u128::from(limits.max_read_bytes)
            && limits
                .decoder_memory
                .check(self.set.decoder_memory(file.folder))
                .is_ok()
    }

    fn later_entries_replace(&self) -> bool {
        // Files of one name in a cabinet are files of their own: Windows'
        // expand keeps the first, 7-Zip and cabextract the last.
        false
    }

    fn solid_group(&self, entry: EntryId) -> Option<u64> {
        let file = self.file(entry).ok()?;
        let folder = &self.set.folders[file.folder];
        (folder.method != Method::Stored).then_some(file.folder as u64)
    }

    fn damage(&self) -> Option<String> {
        self.damage.clone()
    }

    fn unlisted_part(&self) -> Option<String> {
        self.damage().or_else(|| self.unlisted.clone())
    }

    fn checks(&self) -> Vec<String> {
        self.checks.clone()
    }

    fn metadata_properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            volume_count: entry
                .is_none()
                .then(|| u32::try_from(self.set.cabinets.len()).unwrap_or(u32::MAX)),
            decoded_comment: None,
            comment_encoding: None,
            format_details: match entry {
                None => {
                    let mut details = self.facts.clone();
                    details.push(FormatDetail::new("Checks", self.checks.join(" ")));
                    details
                }
                Some(id) => self
                    .file(id)
                    .map(|file| file_details(&self.set, file))
                    .unwrap_or_default(),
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

    fn check_entry(&self, _access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        let file = self.file(id)?;
        match (
            &file.problem,
            self.set.folders[file.folder].method.unsupported(),
        ) {
            (Some(problem), Some(_)) => Err(ArchiveError::Unsupported(problem.clone())),
            _ => Ok(()),
        }
    }

    fn unread_reason(&self, id: EntryId) -> Option<Cow<'_, str>> {
        let error = self.check_entry(EntryAccess::Extract, id).err()?;
        unread(&error)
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

    /// The bytes read, as Copying of the file's size; for a file of a
    /// compressed folder, apart from them, the bytes decoded to reach it.
    fn preview_with_progress(
        &self,
        entry: EntryId,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<u8>, ArchiveError> {
        let file = self.file(entry)?;
        let size = u64::from(file.record.size);
        if size > limits.max_preview_bytes {
            return Err(ArchiveError::LimitExceeded(format!(
                "entry needs {size} bytes; whole-entry preview limit is {} bytes",
                limits.max_preview_bytes
            )));
        }
        limits
            .decoder_memory
            .check(self.set.decoder_memory(file.folder))?;
        let to_reach = (self.set.folders[file.folder].method != Method::Stored)
            .then_some(u64::from(file.record.offset));
        let mut pass = self.pass(Budget {
            max_read: limits.max_read_bytes,
            read_limit: "preview input bytes",
            deadline: Instant::now().checked_add(limits.operation_timeout),
            time_limit: "preview time",
            cancel: cancel.clone(),
        });
        let copying = |read: usize, decoded: u64| {
            OpenProgress::bytes(OpenPhase::Copying, read as u64, Some(size))
                .decoded(decoded, to_reach)
        };
        let mut bytes = Vec::new();
        let decoded = std::cell::Cell::new(0);
        pass.copy(
            file,
            &mut |passed| {
                decoded.set(passed);
                progress.report(copying(0, passed));
            },
            &mut |chunk| {
                bytes.extend_from_slice(chunk);
                progress.report(copying(bytes.len(), decoded.get()));
                Ok(())
            },
        )
        .map_err(|failed| failed.error)?;
        cancel.check()?;
        self.check_unchanged()?;
        Ok(bytes)
    }

    /// A block checksum, where the cabinet records one, covers the data as
    /// stored; a preview compares it as it reads.
    fn preview_checks_data(&self) -> bool {
        false
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        cancel.check()?;
        let started = Instant::now();
        let pass = self.pass(Budget {
            max_read: limits.max_read_bytes,
            read_limit: "entry input bytes",
            deadline: limits.deadline(started),
            time_limit: "extraction time",
            cancel: cancel.clone(),
        });
        Ok(Box::new(CabEntries {
            session: self,
            limits: limits.clone(),
            cancel: cancel.clone(),
            started,
            totals: StreamTotals::default(),
            failure: None,
            pass,
            entry_error: false,
        }))
    }
}

struct CabEntries<'a> {
    session: &'a CabSession,
    limits: StreamLimits,
    cancel: CancellationToken,
    started: Instant,
    totals: StreamTotals,
    failure: Option<ArchiveError>,
    pass: Pass<'a>,
    /// The last failure was in an entry's own data.
    entry_error: bool,
}

impl CabEntries<'_> {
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
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.entry_error = false;
        let result = self.read_entry(entry, sink, progress);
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
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, Failed> {
        self.check()?;
        if self.totals.entries >= self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("streamed entry count".into()).into());
        }
        let file = self.session.file(entry).map_err(Failed::entry)?;
        let entry_size = u64::from(file.record.size);
        self.size_fits(entry_size)?;
        let before = self.totals.bytes_written;
        let discarded_before = self.totals.bytes_discarded;
        let discarded = std::cell::Cell::new(0);
        let mut written = 0;
        let report = std::cell::RefCell::new(progress);
        let at = |written: u64| StreamProgress {
            entry_id: entry,
            bytes_discarded: discarded_before + discarded.get(),
            entry_bytes_written: written,
            total_bytes_written: before + written,
            entry_size,
        };
        let result = self.pass.copy(
            file,
            &mut |passed| {
                discarded.set(passed);
                (report.borrow_mut())(at(0));
            },
            &mut |chunk| {
                sink.write_all(chunk).map_err(ArchiveError::from)?;
                written += chunk.len() as u64;
                (report.borrow_mut())(at(written));
                Ok(())
            },
        );
        self.totals.bytes_discarded = discarded_before + discarded.get();
        self.totals.bytes_written += written;
        self.totals.bytes_read = self.pass.bytes_read();
        let copied = result?;
        self.totals.entries += 1;
        Ok(StreamedEntry {
            entry_id: entry,
            bytes_written: copied.bytes,
            crc32_verified: copied.verified,
        })
    }
}

impl EntryStream for CabEntries<'_> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        let result = (|| {
            self.check()?;
            let mut count = 0_u64;
            let mut total = 0_u64;
            let mut folders = BTreeSet::new();
            for id in entries {
                count += 1;
                let file = self.session.file(id)?;
                total = total.saturating_add(u64::from(file.record.size));
                if file.problem.is_none() {
                    folders.insert(file.folder);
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
            // One folder is decoded at a time.
            let memory = folders
                .into_iter()
                .map(|folder| self.session.set.decoder_memory(folder))
                .max()
                .unwrap_or(0);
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
        self.read(entry, sink, progress)
    }

    fn verify_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.read(entry, sink, progress)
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
        self.pass.finish();
        self.totals.bytes_read = self.pass.bytes_read();
        self.session.check_unchanged()?;
        Ok(self.totals)
    }
}
