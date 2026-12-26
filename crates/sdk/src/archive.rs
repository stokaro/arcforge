use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use arcforge_core::archive::{
    ArchiveCapability, ArchiveEdits, ArchiveError, ArchivePassword, ArchiveSnapshot,
    ConflictChoice, EntryKind as CoreKind, ExtractionOptions, ExtractionPhase, ExtractionProgress,
    ExtractionSelection, ExtractionStatus, FilenamePolicy, IntegrityMode, NO_STAGED_FILES,
    NameChoice, NewFolders, OpenProgress, OpenProgressSink, PasswordStatus, Placement,
    RenameTarget, SaveTarget, SkipReason, TestOutcome as CoreOutcome, TestProgress, WorkPhase,
    WorkProgress, WorkProgressSink, extract_archive_with, open_archive_with_progress, path_below,
    plan_extraction_paths, plan_rename, save_archive_with_progress, test_archive,
};

use crate::error::{Error, ErrorCode, Result};
use crate::folder::{FolderIndex, FolderPlatform};
use crate::job::{Job, Phase, Progress};

/// An entry of an opened archive, stable while that archive stays open.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct EntryId(u64);

impl EntryId {
    pub fn new(id: u64) -> Self {
        Self(id)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for EntryId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// What an entry is.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
    /// A device, a pipe or another kind of entry that extraction does not
    /// write.
    Other,
}

impl EntryKind {
    pub(crate) fn from_core(kind: CoreKind) -> Self {
        match kind {
            CoreKind::File => Self::File,
            CoreKind::Directory => Self::Directory,
            CoreKind::Symlink => Self::Symlink,
            CoreKind::Special => Self::Other,
        }
    }
}

/// One entry of an archive's list.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Entry {
    pub id: EntryId,
    /// The path in the archive, with `/` between folders. Bytes that do
    /// not decode in the archive's name encoding are written `\xNN`.
    pub path: String,
    pub kind: EntryKind,
    /// The size of the entry's data, when the archive records it.
    pub size: Option<u64>,
    /// The size of its packed data, when the archive records it.
    pub compressed_size: Option<u64>,
    /// The entry's data is encrypted.
    pub encrypted: bool,
    /// The modification time as the archive records it, in RFC 3339 form.
    pub modified: Option<String>,
}

/// How to open an archive.
#[non_exhaustive]
#[derive(Clone, Default)]
pub struct OpenOptions {
    /// The password for an encrypted archive or encrypted entries.
    pub password: Option<String>,
}

impl OpenOptions {
    pub fn with_password(mut self, password: impl Into<String>) -> Self {
        self.password = Some(password.into());
        self
    }
}

impl fmt::Debug for OpenOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OpenOptions")
            .field("password", &self.password.as_ref().map(|_| "…"))
            .finish()
    }
}

/// An operation an archive may support.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Operation {
    List,
    Test,
    Extract,
    Delete,
    Rename,
}

impl Operation {
    fn capability(self) -> ArchiveCapability {
        match self {
            Self::List => ArchiveCapability::List,
            Self::Test => ArchiveCapability::Test,
            Self::Extract => ArchiveCapability::Extract,
            Self::Delete => ArchiveCapability::Delete,
            Self::Rename => ArchiveCapability::Rename,
        }
    }
}

/// What a test found.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TestOutcome {
    /// Every entry was read and matched its checksum.
    Verified,
    /// At least one entry is damaged or unreadable.
    Damaged,
    /// Nothing is damaged, and some entries could not be checked.
    Unverified,
    /// A limit stopped the test before every entry was read.
    Incomplete,
}

/// The result of [`Archive::test`].
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TestSummary {
    pub outcome: TestOutcome,
    pub verified: u64,
    pub damaged: u64,
    pub unverified: u64,
    pub not_tested: u64,
    pub bytes_verified: u64,
    /// Why the test stopped early, when a limit stopped it.
    pub stopped: Option<String>,
}

/// What extraction does with an output path that exists.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum OnConflict {
    /// Stop before writing anything.
    #[default]
    Stop,
    /// Leave the existing file and go on.
    Skip,
    /// Replace the existing file.
    Replace,
    /// Write the entry under another name beside it.
    KeepBoth,
}

/// How to extract.
#[non_exhaustive]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ExtractOptions {
    /// Extract into an existing folder. By default the destination is
    /// created and must not exist.
    pub into_existing: bool,
    /// What to do with a file whose path exists, in an existing folder.
    pub on_conflict: OnConflict,
    /// Fail before anything is written when the destination cannot use the
    /// name of an entry, such as `a?.txt` on Windows. By default the entry is
    /// written under a new name, which [`ExtractSummary::changed_names`]
    /// lists.
    pub strict_names: bool,
    /// The entries to extract, with what they contain; all when `None`.
    pub entries: Option<Vec<EntryId>>,
}

impl ExtractOptions {
    /// Set [`strict_names`](Self::strict_names).
    pub fn with_strict_names(mut self) -> Self {
        self.strict_names = true;
        self
    }

    pub fn into_existing(mut self, on_conflict: OnConflict) -> Self {
        self.into_existing = true;
        self.on_conflict = on_conflict;
        self
    }

    pub fn with_entries(mut self, entries: impl IntoIterator<Item = EntryId>) -> Self {
        self.entries = Some(entries.into_iter().collect());
        self
    }
}

/// An entry that was written under another name than in the archive.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChangedName {
    /// The path in the archive.
    pub path: String,
    /// The path below the destination. What is in a folder with a new name
    /// is under that name and is not listed.
    pub written: String,
}

/// The result of [`Archive::extract`].
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtractSummary {
    pub files_written: u64,
    pub directories_created: u64,
    pub links_created: u64,
    pub bytes_written: u64,
    /// Outputs that were not written, such as files skipped because they
    /// existed.
    pub skipped: u64,
    /// The entries among [`Self::skipped`] whose data is damaged or cannot be
    /// read. The others were extracted.
    pub unread: u64,
    /// The entries among [`Self::skipped`] that were asked for and are not in
    /// the result: those of [`Self::unread`], and those that are never
    /// created, such as a device or a link that leads out of the destination.
    pub left_out: u64,
    /// Where the archive itself is damaged, when it can hold more entries
    /// than its list shows. The listed ones were extracted.
    pub archive_damage: Option<String>,
    /// The entries that were written under a new name, because the
    /// destination cannot use the one in the archive.
    pub changed_names: Vec<ChangedName>,
    /// Every entry's data matched its checksum. False when a damaged one was
    /// left out, or when the archive is damaged and can hold more entries.
    pub verified: bool,
    pub warnings: Vec<String>,
}

/// Where an edited copy of an archive is saved.
#[non_exhaustive]
#[derive(Clone, Copy, Debug)]
pub enum SaveTo<'a> {
    /// A new file, which must not exist.
    NewFile(&'a Path),
    /// Over the archive itself, once the copy is written and verified.
    ReplaceSource,
}

/// The result of a save.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SaveSummary {
    /// Where the copy was saved, for display.
    pub destination: String,
    pub entries_removed: u64,
    pub entries_renamed: u64,
    pub entries_retained: u64,
    pub bytes_written: u64,
    /// What the caller should know about the published copy, such as that an
    /// app can refuse its changed ASAR archive, and problems after the copy
    /// was published. The copy is in place.
    pub warnings: Vec<String>,
}

/// An opened archive: its list of entries, read once, and what can be
/// done with it.
///
/// Every operation reads the file again and checks first that it is the
/// file that was opened; one that changed fails with
/// [`ErrorCode::SourceChanged`].
pub struct Archive {
    snapshot: Arc<ArchiveSnapshot>,
    entries: Vec<Entry>,
}

impl fmt::Debug for Archive {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Archive")
            .field("path", &self.snapshot.path())
            .field("format", &self.format())
            .field("entries", &self.entries.len())
            .finish()
    }
}

fn password(text: Option<&String>) -> Result<Option<ArchivePassword>> {
    text.map(|text| {
        ArchivePassword::new(text.clone()).ok_or_else(|| Error::invalid("the password is empty"))
    })
    .transpose()
}

fn opening(progress: OpenProgress) -> Progress {
    Progress::new(
        Phase::Opening,
        (progress.entries, progress.total_entries.unwrap_or(0)),
        (progress.bytes, progress.total_bytes.unwrap_or(0)),
    )
}

fn saving(progress: WorkProgress) -> Progress {
    let phase = match progress.phase {
        WorkPhase::Verifying | WorkPhase::Checking | WorkPhase::CheckingWritten => Phase::Verifying,
        WorkPhase::Entries | WorkPhase::Writing => Phase::Writing,
    };
    Progress::new(phase, (progress.done, progress.total), (progress.bytes, 0))
}

impl Archive {
    /// Open the archive at `path` and read its list of entries.
    pub fn open(path: impl AsRef<Path>, options: &OpenOptions, job: &Job) -> Result<Self> {
        let password = password(options.password.as_ref())?;
        let reporter = job.reporter();
        let send = reporter.sender();
        let sink = OpenProgressSink::new(move |progress| send(opening(progress)));
        let snapshot = open_archive_with_progress(
            path.as_ref(),
            &FilenamePolicy::default(),
            &job.limits().opening(),
            job.token(),
            password.as_ref(),
            &sink,
        )?;
        if let Some(password) = &password
            && snapshot.password_status() == PasswordStatus::Missing
        {
            snapshot.unlock(password, None, job.token())?;
        }
        snapshot.require(ArchiveCapability::List)?;
        let entries = snapshot
            .entries
            .iter()
            .map(|entry| Entry {
                id: EntryId(entry.id),
                path: entry.name.display.clone(),
                kind: EntryKind::from_core(entry.kind),
                size: entry.container.size,
                compressed_size: entry.container.packed_size,
                encrypted: entry.encrypted,
                modified: entry.modified.clone(),
            })
            .collect();
        Ok(Self {
            snapshot: Arc::new(snapshot),
            entries,
        })
    }

    /// The file the archive was opened from.
    pub fn path(&self) -> &Path {
        self.snapshot.path()
    }

    /// The format's identity, as the capability report names it, such as
    /// `zip`, `7z` or `tar-pax`.
    pub fn format(&self) -> &str {
        &self.snapshot.capabilities().format.id
    }

    /// The archive's entries, in the order the archive lists them.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Build a read-only tree of the current list, without opening payloads.
    /// The job's entry limit applies separately to the input list and to
    /// visible items including implied directories, excluding the root.
    pub fn folder_index(&self, platform: FolderPlatform, job: &Job) -> Result<FolderIndex> {
        FolderIndex::build(&self.snapshot, platform, job)
    }

    /// Verify the source once for a group of reads of stored ZIP or
    /// contiguous raw TAR files. Each subsequent open checks the selected
    /// member. A provider without positioned reads returns Unsupported.
    pub fn positioned_reads(&self, job: &Job) -> Result<crate::PositionedReads> {
        Ok(crate::PositionedReads(
            self.snapshot
                .positioned_reads(&job.limits().opening(), job.token())?,
        ))
    }

    /// Keep a private cache for compressed members. Both the maximum
    /// file count and total uncompressed bytes must fit. Creating a cache
    /// verifies the source without decoding any payload. A cache owns its
    /// reference to the listing, independent of this handle.
    pub fn decoded_cache(
        &self,
        max_files: usize,
        max_bytes: u64,
        job: &Job,
    ) -> Result<crate::DecodedCache> {
        use arcforge_core::archive::{CacheLimits, DecodedCache};
        Ok(crate::DecodedCache(DecodedCache::new(
            Arc::clone(&self.snapshot),
            CacheLimits {
                max_files,
                max_bytes,
            },
            &job.limits().opening(),
            job.token(),
        )?))
    }

    /// Whether this archive supports `operation`, in this build.
    pub fn supports(&self, operation: Operation) -> bool {
        self.snapshot
            .capabilities()
            .supports(operation.capability())
    }

    fn check_ids(&self, ids: &[EntryId]) -> Result<BTreeSet<u64>> {
        let known: BTreeSet<u64> = self.entries.iter().map(|entry| entry.id.0).collect();
        let mut chosen = BTreeSet::new();
        for id in ids {
            if !known.contains(&id.0) {
                return Err(Error::invalid(format!("the archive has no entry {id}")));
            }
            chosen.insert(id.0);
        }
        Ok(chosen)
    }

    /// Read every entry and check it against its checksum.
    pub fn test(&self, job: &Job) -> Result<TestSummary> {
        let reporter = job.reporter();
        let report = test_archive(
            &self.snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            &job.limits().streaming(),
            job.token(),
            &mut |progress: TestProgress| {
                reporter.report(Progress::new(
                    Phase::Testing,
                    (progress.entries_done as u64, progress.entries_total as u64),
                    (progress.bytes_done, 0),
                ));
            },
        )?;
        Ok(TestSummary {
            outcome: match report.outcome {
                CoreOutcome::Verified => TestOutcome::Verified,
                CoreOutcome::Damaged => TestOutcome::Damaged,
                CoreOutcome::Unverified => TestOutcome::Unverified,
                CoreOutcome::Incomplete => TestOutcome::Incomplete,
            },
            verified: report.verified as u64,
            damaged: report.damaged as u64,
            unverified: report.unverified as u64,
            not_tested: report.not_tested as u64,
            bytes_verified: report.bytes_verified,
            stopped: report.stopped,
        })
    }

    /// Fail when a selected entry leads out of any destination. The app leaves
    /// such an entry out and says so. A program that only looks at the result
    /// of the call has to learn of it there.
    fn check_reach(&self, selection: &ExtractionSelection, job: &Job) -> Result<()> {
        // A path that is only too long is left out, and counted there.
        let climbs = |path: &str| path_below(path, path.ends_with('/')).is_none();
        if !(self.snapshot.entries.iter()).any(|entry| climbs(&entry.name.display)) {
            return Ok(());
        }
        let limits = job.limits().extraction();
        let plan = plan_extraction_paths(&self.snapshot, selection, &limits, job.token())?;
        let unsafe_path = plan
            .skipped
            .into_iter()
            .find(|output| output.reason == SkipReason::UnsafePath && climbs(&output.path));
        unsafe_path.map_or(Ok(()), |output| {
            Err(Error::from(ArchiveError::UnsafeEntryPath {
                entry_id: output.entry_id.unwrap_or_default(),
                reason: format!("{} leads out of the destination", output.path),
            }))
        })
    }

    /// Extract into `destination`: a new folder, or an existing one with
    /// [`ExtractOptions::into_existing`]. Nothing is written outside it; an
    /// entry whose path would leave it fails the extraction before any
    /// file is written.
    pub fn extract(
        &self,
        destination: impl AsRef<Path>,
        options: &ExtractOptions,
        job: &Job,
    ) -> Result<ExtractSummary> {
        let selection = match &options.entries {
            None => ExtractionSelection::All,
            Some(ids) => ExtractionSelection::Entries(self.check_ids(ids)?.into_iter().collect()),
        };
        let files = match options.on_conflict {
            OnConflict::Stop => ConflictChoice::Stop,
            OnConflict::Skip => ConflictChoice::Skip,
            OnConflict::Replace => ConflictChoice::Replace,
            OnConflict::KeepBoth => ConflictChoice::KeepBoth,
        };
        let core = ExtractionOptions {
            placement: if options.into_existing {
                Placement::ExistingDirectory
            } else {
                Placement::NewDirectory
            },
            files,
            names: if options.strict_names {
                NameChoice::Stop
            } else {
                NameChoice::Change
            },
            choices: BTreeMap::new(),
            ..ExtractionOptions::default()
        };
        self.check_reach(&selection, job)?;
        let reporter = job.reporter();
        let report = extract_archive_with(
            &self.snapshot,
            &selection,
            destination.as_ref(),
            &core,
            &job.limits().extraction(),
            job.token(),
            &mut |progress: ExtractionProgress| {
                let phase = match progress.phase {
                    ExtractionPhase::Finalizing => Phase::Publishing,
                    ExtractionPhase::Checking
                    | ExtractionPhase::ReadingMetadata
                    | ExtractionPhase::Extracting => Phase::Extracting,
                };
                reporter.report(Progress::new(
                    phase,
                    (progress.completed_entries, progress.total_entries),
                    (progress.bytes_written, progress.total_bytes),
                ));
            },
        )?;
        match report.status {
            ExtractionStatus::Completed => Ok(ExtractSummary {
                files_written: report.files_written,
                directories_created: report.directories_created,
                links_created: report.links_created,
                bytes_written: report.bytes_written,
                skipped: report.skipped.len() as u64,
                unread: report.unread(),
                left_out: report.left_out(),
                changed_names: report
                    .changed_names
                    .into_iter()
                    .map(|name| ChangedName {
                        path: name.path,
                        written: name.written,
                    })
                    .collect(),
                verified: report.crc32_verified && report.archive_damage.is_none(),
                archive_damage: report.archive_damage,
                warnings: report.warnings,
            }),
            ExtractionStatus::Cancelled => Err(report.error.map_or_else(
                || Error::new(ErrorCode::Canceled, "archive operation canceled"),
                Error::from,
            )),
            ExtractionStatus::Failed => Err(report.error.map_or_else(
                || Error::new(ErrorCode::Other, "the extraction failed"),
                Error::from,
            )),
        }
    }

    fn save(&self, edits: ArchiveEdits<'_>, to: SaveTo<'_>, job: &Job) -> Result<SaveSummary> {
        let target = match to {
            SaveTo::NewFile(path) => SaveTarget::NewFile(path),
            SaveTo::ReplaceSource => SaveTarget::ReplaceSource,
        };
        let reporter = job.reporter();
        let send = reporter.sender();
        let sink = WorkProgressSink::new(move |progress| send(saving(progress)));
        let saved = save_archive_with_progress(
            &self.snapshot,
            edits,
            target,
            &job.limits().streaming(),
            job.token(),
            &sink,
        )?;
        let report = saved.report;
        let mut warnings: Vec<_> = self
            .snapshot
            .change_warning()
            .map(|change| change.after(report.publication).to_owned())
            .into_iter()
            .chain(self.snapshot.input_warnings(edits))
            .collect();
        warnings.extend(report.post_commit_warnings);
        Ok(SaveSummary {
            destination: report.destination,
            entries_removed: report.entries_removed as u64,
            entries_renamed: report.entries_renamed as u64,
            entries_retained: report.entries_retained as u64,
            bytes_written: report.bytes_written,
            warnings,
        })
    }

    /// Save a copy of the archive without `entries`. The archive itself is
    /// unchanged unless `to` is [`SaveTo::ReplaceSource`], and then only
    /// once the copy is written and verified.
    pub fn delete(&self, entries: &[EntryId], to: SaveTo<'_>, job: &Job) -> Result<SaveSummary> {
        self.snapshot.require(ArchiveCapability::Delete)?;
        if entries.is_empty() {
            return Err(Error::invalid("choose at least one entry to delete"));
        }
        let removed = self.check_ids(entries)?;
        let edits = ArchiveEdits {
            removed: &removed,
            renamed: &Default::default(),
            utf8: &Default::default(),
            archive_comment: None,
            new_folders: &NewFolders::new(),
            files: &NO_STAGED_FILES,
        };
        self.save(edits, to, job)
    }

    /// Save a copy of the archive with `entry` renamed to `name`, a name
    /// without folders. A folder's entries move with it.
    pub fn rename(
        &self,
        entry: EntryId,
        name: &str,
        to: SaveTo<'_>,
        job: &Job,
    ) -> Result<SaveSummary> {
        self.snapshot.require(ArchiveCapability::Rename)?;
        self.check_ids(&[entry])?;
        let removed = BTreeSet::new();
        let renamed = plan_rename(
            &self.snapshot,
            &removed,
            RenameTarget::Entry(entry.0),
            name,
            job.token(),
        )?;
        let edits = ArchiveEdits {
            removed: &removed,
            renamed: &renamed,
            utf8: &Default::default(),
            archive_comment: None,
            new_folders: &NewFolders::new(),
            files: &NO_STAGED_FILES,
        };
        self.save(edits, to, job)
    }
}
