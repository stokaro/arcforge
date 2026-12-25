//! The C library's types, and the work behind each exported function on
//! references the `abi` module has checked. Nothing here reads a raw
//! pointer.

use std::ffi::{CString, c_char};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use arcforge_sdk::{
    Archive, CreateOptions, EntryId, EntryKind, Error, ErrorCode, ExtractOptions, Format, Job,
    Limits, OnConflict, OpenOptions, Operation, Phase, Progress, SaveTo, TestOutcome,
};

/// The result of a call. `ARCFORGE_STATUS_OK` is success; every other value is a
/// failure, whose sentence `arcforge_job_message` gives. The numbers are
/// stable, and a later version adds new ones: treat an unknown one as
/// `ARCFORGE_STATUS_OTHER`.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArcforgeStatus {
    Ok = 0,
    InvalidArgument = 1,
    Io = 2,
    InvalidArchive = 3,
    Unsupported = 4,
    LimitExceeded = 5,
    Canceled = 6,
    SourceChanged = 7,
    PasswordRequired = 8,
    WrongPassword = 9,
    UnsafePath = 10,
    DestinationExists = 11,
    InsufficientSpace = 12,
    MemoryNeeded = 13,
    ChecksumMismatch = 14,
    ProviderUnavailable = 15,
    MissingPart = 16,
    Other = 99,
    Internal = 100,
}

impl ArcforgeStatus {
    pub(crate) fn from_code(code: ErrorCode) -> Self {
        match code {
            ErrorCode::InvalidArgument => Self::InvalidArgument,
            ErrorCode::Io => Self::Io,
            ErrorCode::InvalidArchive => Self::InvalidArchive,
            ErrorCode::Unsupported => Self::Unsupported,
            ErrorCode::LimitExceeded => Self::LimitExceeded,
            ErrorCode::Canceled => Self::Canceled,
            ErrorCode::SourceChanged => Self::SourceChanged,
            ErrorCode::PasswordRequired => Self::PasswordRequired,
            ErrorCode::WrongPassword => Self::WrongPassword,
            ErrorCode::UnsafePath => Self::UnsafePath,
            ErrorCode::DestinationExists => Self::DestinationExists,
            ErrorCode::InsufficientSpace => Self::InsufficientSpace,
            ErrorCode::MemoryNeeded => Self::MemoryNeeded,
            ErrorCode::ChecksumMismatch => Self::ChecksumMismatch,
            ErrorCode::ProviderUnavailable => Self::ProviderUnavailable,
            ErrorCode::MissingPart => Self::MissingPart,
            ErrorCode::Internal => Self::Internal,
            _ => Self::Other,
        }
    }

    /// The status's name, as the header spells it.
    pub(crate) fn name(number: i32) -> &'static std::ffi::CStr {
        match number {
            0 => c"ARCFORGE_STATUS_OK",
            1 => c"ARCFORGE_STATUS_INVALID_ARGUMENT",
            2 => c"ARCFORGE_STATUS_IO",
            3 => c"ARCFORGE_STATUS_INVALID_ARCHIVE",
            4 => c"ARCFORGE_STATUS_UNSUPPORTED",
            5 => c"ARCFORGE_STATUS_LIMIT_EXCEEDED",
            6 => c"ARCFORGE_STATUS_CANCELED",
            7 => c"ARCFORGE_STATUS_SOURCE_CHANGED",
            8 => c"ARCFORGE_STATUS_PASSWORD_REQUIRED",
            9 => c"ARCFORGE_STATUS_WRONG_PASSWORD",
            10 => c"ARCFORGE_STATUS_UNSAFE_PATH",
            11 => c"ARCFORGE_STATUS_DESTINATION_EXISTS",
            12 => c"ARCFORGE_STATUS_INSUFFICIENT_SPACE",
            13 => c"ARCFORGE_STATUS_MEMORY_NEEDED",
            14 => c"ARCFORGE_STATUS_CHECKSUM_MISMATCH",
            15 => c"ARCFORGE_STATUS_PROVIDER_UNAVAILABLE",
            16 => c"ARCFORGE_STATUS_MISSING_PART",
            99 => c"ARCFORGE_STATUS_OTHER",
            100 => c"ARCFORGE_STATUS_INTERNAL",
            _ => c"ARCFORGE_STATUS_UNKNOWN",
        }
    }
}

/// What an operation is doing when it reports progress.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArcforgePhase {
    Opening = 1,
    Testing = 2,
    Extracting = 3,
    Writing = 4,
    Verifying = 5,
    Publishing = 6,
}

/// How far an operation has come. A total of 0 means it is not known.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ArcforgeProgress {
    pub phase: ArcforgePhase,
    pub entries_done: u64,
    pub entries_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

impl ArcforgeProgress {
    pub(crate) fn from_progress(progress: Progress) -> Self {
        Self {
            phase: match progress.phase {
                Phase::Opening => ArcforgePhase::Opening,
                Phase::Testing => ArcforgePhase::Testing,
                Phase::Extracting => ArcforgePhase::Extracting,
                Phase::Verifying => ArcforgePhase::Verifying,
                Phase::Publishing => ArcforgePhase::Publishing,
                _ => ArcforgePhase::Writing,
            },
            entries_done: progress.entries_done,
            entries_total: progress.entries_total,
            bytes_done: progress.bytes_done,
            bytes_total: progress.bytes_total,
        }
    }
}

/// Bounds on a job's operations; 0 leaves a bound off. With every bound
/// off, extraction stops only to keep its destination disk's reserve free.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ArcforgeLimits {
    /// The most entries an archive may list, and an operation may handle.
    pub max_entries: u64,
    /// The most bytes an operation may read from the archive.
    pub max_read_bytes: u64,
    /// The most bytes an extraction may write, or a new archive may hold.
    pub max_output_bytes: u64,
    /// The most memory a decoder may take for its dictionary or window.
    pub max_memory_bytes: u64,
    /// How long an operation may take, in milliseconds.
    pub timeout_ms: u64,
}

impl ArcforgeLimits {
    pub(crate) fn to_limits(self) -> Limits {
        let mut limits = Limits::default();
        let set = |value: u64| (value != 0).then_some(value);
        limits.max_entries = set(self.max_entries);
        limits.max_read_bytes = set(self.max_read_bytes);
        limits.max_output_bytes = set(self.max_output_bytes);
        limits.max_memory_bytes = set(self.max_memory_bytes);
        limits.timeout = set(self.timeout_ms).map(Duration::from_millis);
        limits
    }
}

/// What an entry is.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArcforgeEntryKind {
    File = 1,
    Directory = 2,
    Symlink = 3,
    Other = 4,
}

impl From<EntryKind> for ArcforgeEntryKind {
    fn from(entry: EntryKind) -> Self {
        match entry {
            EntryKind::File => Self::File,
            EntryKind::Directory => Self::Directory,
            EntryKind::Symlink => Self::Symlink,
            _ => Self::Other,
        }
    }
}

/// The entry's data is encrypted.
pub const ARCFORGE_ENTRY_ENCRYPTED: u32 = 1;
/// `size` holds the entry's size; the archive records it.
pub const ARCFORGE_ENTRY_HAS_SIZE: u32 = 2;
/// `compressed_size` holds the size of its packed data.
pub const ARCFORGE_ENTRY_HAS_COMPRESSED_SIZE: u32 = 4;

/// One entry of an archive. `path` is the path in the archive, UTF-8
/// with `/` between folders and a terminating NUL; `path_length` counts its
/// bytes without that NUL. It belongs to the archive handle and stays
/// valid until `arcforge_archive_free`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ArcforgeEntry {
    pub id: u64,
    pub path: *const c_char,
    pub path_length: usize,
    pub kind: ArcforgeEntryKind,
    /// `ARCFORGE_ENTRY_*` flags.
    pub flags: u32,
    pub size: u64,
    pub compressed_size: u64,
}

/// An operation an archive may support, for `arcforge_archive_supports`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArcforgeOperation {
    List = 1,
    Test = 2,
    Extract = 3,
    Delete = 4,
    Rename = 5,
}

impl ArcforgeOperation {
    fn from_number(number: u32) -> Option<Self> {
        [
            Self::List,
            Self::Test,
            Self::Extract,
            Self::Delete,
            Self::Rename,
        ]
        .into_iter()
        .find(|operation| *operation as u32 == number)
    }
}

/// What a test found.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArcforgeTestOutcome {
    /// Every entry was read and matched its checksum.
    Verified = 1,
    /// At least one entry is damaged or unreadable.
    Damaged = 2,
    /// Nothing is damaged, and some entries could not be checked.
    Unverified = 3,
    /// A limit stopped the test before every entry was read.
    Incomplete = 4,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ArcforgeTestResult {
    pub outcome: ArcforgeTestOutcome,
    pub verified: u64,
    pub damaged: u64,
    pub unverified: u64,
    pub not_tested: u64,
    pub bytes_verified: u64,
}

/// What extraction does with a file that exists, in an existing folder.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArcforgeConflict {
    /// Stop before writing anything.
    Stop = 0,
    /// Leave the existing file and go on.
    Skip = 1,
    /// Replace the existing file.
    Replace = 2,
    /// Write the entry under another name beside it.
    KeepBoth = 3,
}

impl ArcforgeConflict {
    fn from_number(number: u32) -> Option<Self> {
        [Self::Stop, Self::Skip, Self::Replace, Self::KeepBoth]
            .into_iter()
            .find(|conflict| *conflict as u32 == number)
    }
}

/// How to extract. Zeroed, it extracts every entry into a new folder.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ArcforgeExtractOptions {
    /// Nonzero: extract into an existing folder.
    pub into_existing: u32,
    /// An `arcforge_conflict` value, for a file that exists.
    pub on_conflict: u32,
    /// The entries to extract, with what they contain; all when NULL.
    pub entries: *const u64,
    pub entry_count: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ArcforgeExtractResult {
    pub files_written: u64,
    pub directories_created: u64,
    pub links_created: u64,
    pub bytes_written: u64,
    /// Outputs that were not written, such as damaged entries.
    pub skipped: u64,
    /// Every entry's data matched its checksum. False when a damaged one was
    /// left out, or when the archive is damaged and can hold more entries.
    pub verified: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ArcforgeSaveResult {
    pub entries_removed: u64,
    pub entries_renamed: u64,
    pub entries_retained: u64,
    pub bytes_written: u64,
}

/// The format of a new archive.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArcforgeFormat {
    Zip = 0,
    SevenZip = 1,
    Tar = 2,
    TarGz = 3,
    TarXz = 4,
}

impl ArcforgeFormat {
    fn from_number(number: u32) -> Option<Self> {
        [
            Self::Zip,
            Self::SevenZip,
            Self::Tar,
            Self::TarGz,
            Self::TarXz,
        ]
        .into_iter()
        .find(|format| *format as u32 == number)
    }
}

/// How to create an archive. Zeroed but for `level`, which is -1 for the
/// format's default, it creates a ZIP.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ArcforgeCreateOptions {
    /// An `arcforge_format` value.
    pub format: u32,
    /// 0 (store) to 9, or -1 for the format's default.
    pub level: i32,
    /// Encrypt every file with AES-256 under this UTF-8 password; ZIP and
    /// 7z only. NULL for none.
    pub password: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ArcforgeCreateResult {
    /// Files, symbolic links stored as links included.
    pub files: u64,
    pub folders: u64,
    pub bytes_written: u64,
}

/// A progress callback, as the `abi` module wraps the caller's.
pub(crate) type Report = Arc<dyn Fn(Progress) + Send + Sync>;

/// A job: limits, a progress callback, a cancellation flag, the message
/// of its last failed call and the warnings of its last call.
pub struct ArcforgeJob {
    job: Mutex<Job>,
    progress: Mutex<Option<Report>>,
    message: Mutex<CString>,
    warnings: Mutex<Vec<CString>>,
}

impl ArcforgeJob {
    pub(crate) fn new() -> Self {
        Self {
            job: Mutex::new(Job::new()),
            progress: Mutex::new(None),
            message: Mutex::new(CString::default()),
            warnings: Mutex::new(Vec::new()),
        }
    }

    /// The job for one operation: its limits, its callback and its flag.
    pub(crate) fn job(&self) -> Job {
        let job = self
            .job
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        match self
            .progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        {
            Some(report) => job.with_progress(move |progress| report(progress)),
            None => job,
        }
    }

    pub(crate) fn set_limits(&self, limits: ArcforgeLimits) {
        let mut job = self.job.lock().unwrap_or_else(PoisonError::into_inner);
        let current = std::mem::take(&mut *job);
        *job = current.with_limits(limits.to_limits());
    }

    pub(crate) fn set_progress(&self, report: Option<Report>) {
        *self.progress.lock().unwrap_or_else(PoisonError::into_inner) = report;
    }

    pub(crate) fn cancel(&self) {
        self.job
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .cancel();
    }

    pub(crate) fn set_message(&self, text: &str) {
        *self.message.lock().unwrap_or_else(PoisonError::into_inner) = c_text(text);
    }

    pub(crate) fn set_warnings(&self, warnings: &[String]) {
        *self.warnings.lock().unwrap_or_else(PoisonError::into_inner) =
            warnings.iter().map(|text| c_text(text)).collect();
    }

    pub(crate) fn warning_count(&self) -> usize {
        self.warnings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Warning `index`, or NULL past the last. Its bytes stay where they
    /// are until the next call with this job replaces the warnings.
    pub(crate) fn warning(&self, index: usize) -> *const c_char {
        self.warnings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(index)
            .map_or(std::ptr::null(), |text| text.as_ptr())
    }

    /// The message's bytes stay where they are until the next call with
    /// this job replaces them.
    pub(crate) fn message(&self) -> *const c_char {
        self.message
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ptr()
    }
}

/// Checked source for independent positioned reads.
pub struct ArcforgeReads(arcforge_sdk::PositionedReads);

/// A member whose byte ranges can be read without extracting it.
pub struct ArcforgeMember(arcforge_sdk::PositionedMember);

/// Private checked copies for one archive. Mutations require exclusive access.
pub struct ArcforgeCache(arcforge_sdk::DecodedCache);

impl ArcforgeCache {
    pub(crate) fn files(&self) -> usize {
        self.0.files()
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.0.bytes()
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    pub(crate) fn prepare(&mut self, entries: &[u64], job: &Job) -> Result<u64, Error> {
        // Capacity cannot exceed the number of entries in the open listing.
        if entries.len() > self.0.capacity()
            || job
                .limits()
                .max_entries
                .is_some_and(|max| entries.len() as u64 > max)
        {
            return Err(Error::new(
                ErrorCode::LimitExceeded,
                "decoded cache entry count",
            ));
        }
        let ids: Vec<_> = entries.iter().copied().map(EntryId::new).collect();
        self.0.prepare(&ids, job)
    }

    pub(crate) fn read_at(
        &mut self,
        entry: u64,
        offset: u64,
        capacity: usize,
        job: &Job,
    ) -> Result<Option<Vec<u8>>, Error> {
        self.0.read_at(EntryId::new(entry), offset, capacity, job)
    }
}

impl ArcforgeReads {
    pub(crate) fn open(&self, entry: u64, job: &Job) -> Result<ArcforgeMember, Error> {
        self.0
            .open(EntryId::new(entry), job)?
            .map(ArcforgeMember)
            .ok_or_else(|| {
                Error::new(
                    ErrorCode::Unsupported,
                    "This entry cannot be read directly.",
                )
            })
    }
}

impl ArcforgeMember {
    pub(crate) fn size(&self) -> u64 {
        self.0.size()
    }

    pub(crate) fn read_at(
        &self,
        offset: u64,
        capacity: usize,
        job: &Job,
    ) -> Result<Vec<u8>, Error> {
        self.0.read_at(offset, capacity, job)
    }
}

/// An opened archive and the C copies of its entries' paths.
pub struct ArcforgeArchive {
    archive: Archive,
    format: CString,
    paths: Vec<CString>,
}

/// Text the library returns, such as the capability report: UTF-8 with a
/// terminating NUL. Free it with `arcforge_string_free`.
pub struct ArcforgeString {
    text: CString,
}

impl ArcforgeString {
    pub(crate) fn new(text: String) -> Self {
        Self {
            text: CString::new(text).unwrap_or_default(),
        }
    }

    pub(crate) fn data(&self) -> *const c_char {
        self.text.as_ptr()
    }

    pub(crate) fn length(&self) -> usize {
        self.text.as_bytes().len()
    }
}

fn nul_free(text: &str) -> CString {
    CString::new(text.replace('\0', "\\0")).unwrap_or_default()
}

pub(crate) fn open(
    job: &Job,
    path: &str,
    password: Option<&str>,
) -> Result<ArcforgeArchive, Error> {
    let mut options = OpenOptions::default();
    if let Some(password) = password {
        options = options.with_password(password);
    }
    let archive = Archive::open(Path::new(path), &options, job)?;
    let format = nul_free(archive.format());
    let paths = archive
        .entries()
        .iter()
        .map(|entry| CString::new(entry.path.as_bytes()).unwrap_or_else(|_| nul_free(&entry.path)))
        .collect();
    Ok(ArcforgeArchive {
        archive,
        format,
        paths,
    })
}

impl ArcforgeArchive {
    pub(crate) fn cache(
        &self,
        max_files: usize,
        max_bytes: u64,
        job: &Job,
    ) -> Result<ArcforgeCache, Error> {
        self.archive
            .decoded_cache(max_files, max_bytes, job)
            .map(ArcforgeCache)
    }

    pub(crate) fn reads(&self, job: &Job) -> Result<ArcforgeReads, Error> {
        self.archive.positioned_reads(job).map(ArcforgeReads)
    }

    pub(crate) fn folder(
        &self,
        platform: u32,
        job: &Job,
    ) -> Result<crate::folder::ArcforgeFolder, Error> {
        crate::folder::ArcforgeFolder::build(&self.archive, platform, job)
    }

    pub(crate) fn format(&self) -> *const c_char {
        self.format.as_ptr()
    }

    pub(crate) fn entry_count(&self) -> usize {
        self.paths.len()
    }

    pub(crate) fn entry(&self, index: usize) -> Option<ArcforgeEntry> {
        let entry = self.archive.entries().get(index)?;
        let path = self.paths.get(index)?;
        let mut flags = 0;
        if entry.encrypted {
            flags |= ARCFORGE_ENTRY_ENCRYPTED;
        }
        if entry.size.is_some() {
            flags |= ARCFORGE_ENTRY_HAS_SIZE;
        }
        if entry.compressed_size.is_some() {
            flags |= ARCFORGE_ENTRY_HAS_COMPRESSED_SIZE;
        }
        Some(ArcforgeEntry {
            id: entry.id.get(),
            path: path.as_ptr(),
            path_length: path.as_bytes().len(),
            kind: entry.kind.into(),
            flags,
            size: entry.size.unwrap_or(0),
            compressed_size: entry.compressed_size.unwrap_or(0),
        })
    }

    pub(crate) fn supports(&self, operation: u32) -> bool {
        let operation = match ArcforgeOperation::from_number(operation) {
            Some(ArcforgeOperation::List) => Operation::List,
            Some(ArcforgeOperation::Test) => Operation::Test,
            Some(ArcforgeOperation::Extract) => Operation::Extract,
            Some(ArcforgeOperation::Delete) => Operation::Delete,
            Some(ArcforgeOperation::Rename) => Operation::Rename,
            None => return false,
        };
        self.archive.supports(operation)
    }

    pub(crate) fn test(&self, job: &Job) -> Result<ArcforgeTestResult, Error> {
        let summary = self.archive.test(job)?;
        Ok(ArcforgeTestResult {
            outcome: match summary.outcome {
                TestOutcome::Verified => ArcforgeTestOutcome::Verified,
                TestOutcome::Damaged => ArcforgeTestOutcome::Damaged,
                TestOutcome::Incomplete => ArcforgeTestOutcome::Incomplete,
                _ => ArcforgeTestOutcome::Unverified,
            },
            verified: summary.verified,
            damaged: summary.damaged,
            unverified: summary.unverified,
            not_tested: summary.not_tested,
            bytes_verified: summary.bytes_verified,
        })
    }

    pub(crate) fn extract(
        &self,
        job: &ArcforgeJob,
        destination: &str,
        into_existing: bool,
        on_conflict: u32,
        entries: Option<&[u64]>,
    ) -> Result<ArcforgeExtractResult, Error> {
        let mut options = ExtractOptions::default();
        if into_existing {
            let conflict = match ArcforgeConflict::from_number(on_conflict) {
                Some(ArcforgeConflict::Stop) => OnConflict::Stop,
                Some(ArcforgeConflict::Skip) => OnConflict::Skip,
                Some(ArcforgeConflict::Replace) => OnConflict::Replace,
                Some(ArcforgeConflict::KeepBoth) => OnConflict::KeepBoth,
                None => return Err(invalid("on_conflict is not an arcforge_conflict value")),
            };
            options = options.into_existing(conflict);
        }
        if let Some(entries) = entries {
            options = options.with_entries(entries.iter().copied().map(EntryId::new));
        }
        let summary = self
            .archive
            .extract(Path::new(destination), &options, &job.job())?;
        let changed = summary.changed_names.iter();
        let changed = changed.map(|name| {
            format!(
                "The folder cannot use the name of {:?}, so it was written as {:?}.",
                name.path, name.written
            )
        });
        let warnings = summary.warnings.iter().cloned().chain(changed);
        job.set_warnings(&warnings.collect::<Vec<_>>());
        Ok(ArcforgeExtractResult {
            files_written: summary.files_written,
            directories_created: summary.directories_created,
            links_created: summary.links_created,
            bytes_written: summary.bytes_written,
            skipped: summary.skipped,
            verified: summary.verified,
        })
    }

    pub(crate) fn delete(
        &self,
        job: &ArcforgeJob,
        entries: &[u64],
        destination: Option<&str>,
    ) -> Result<ArcforgeSaveResult, Error> {
        let ids: Vec<EntryId> = entries.iter().copied().map(EntryId::new).collect();
        let summary = self
            .archive
            .delete(&ids, save_to(destination), &job.job())?;
        job.set_warnings(&summary.warnings);
        Ok(saved(&summary))
    }

    pub(crate) fn rename(
        &self,
        job: &ArcforgeJob,
        entry: u64,
        name: &str,
        destination: Option<&str>,
    ) -> Result<ArcforgeSaveResult, Error> {
        let summary =
            self.archive
                .rename(EntryId::new(entry), name, save_to(destination), &job.job())?;
        job.set_warnings(&summary.warnings);
        Ok(saved(&summary))
    }
}

fn save_to(destination: Option<&str>) -> SaveTo<'_> {
    match destination {
        Some(path) => SaveTo::NewFile(Path::new(path)),
        None => SaveTo::ReplaceSource,
    }
}

fn saved(summary: &arcforge_sdk::SaveSummary) -> ArcforgeSaveResult {
    ArcforgeSaveResult {
        entries_removed: summary.entries_removed,
        entries_renamed: summary.entries_renamed,
        entries_retained: summary.entries_retained,
        bytes_written: summary.bytes_written,
    }
}

/// `text` for C, a NUL in it written as `\0`.
fn c_text(text: &str) -> CString {
    CString::new(text.replace('\0', "\\0")).unwrap_or_default()
}

pub(crate) fn invalid(message: &str) -> Error {
    Error::new(ErrorCode::InvalidArgument, message)
}

/// Create an archive, and keep the call's warnings in `job`.
pub(crate) fn create(
    job: &ArcforgeJob,
    inputs: &[&str],
    destination: &str,
    format: u32,
    level: i32,
    password: Option<&str>,
) -> Result<ArcforgeCreateResult, Error> {
    let format = match ArcforgeFormat::from_number(format) {
        Some(ArcforgeFormat::Zip) => Format::Zip,
        Some(ArcforgeFormat::SevenZip) => Format::SevenZip,
        Some(ArcforgeFormat::Tar) => Format::Tar,
        Some(ArcforgeFormat::TarGz) => Format::TarGz,
        Some(ArcforgeFormat::TarXz) => Format::TarXz,
        None => return Err(invalid("format is not an arcforge_format value")),
    };
    let mut options = CreateOptions::default().with_format(format);
    match level {
        -1 => {}
        0..=9 => options = options.with_level(level as u8),
        _ => return Err(invalid("level is from 0 to 9, or -1 for the default")),
    }
    if let Some(password) = password {
        options = options.with_password(password);
    }
    let inputs: Vec<&Path> = inputs.iter().map(Path::new).collect();
    let summary = arcforge_sdk::create(&inputs, Path::new(destination), &options, &job.job())?;
    job.set_warnings(&summary.warnings);
    Ok(ArcforgeCreateResult {
        files: summary.files + summary.links,
        folders: summary.folders,
        bytes_written: summary.bytes_written,
    })
}

pub(crate) fn capabilities() -> ArcforgeString {
    ArcforgeString::new(arcforge_sdk::capabilities().to_json())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_keep_the_facade_numbers() {
        for code in [
            ErrorCode::InvalidArgument,
            ErrorCode::Io,
            ErrorCode::InvalidArchive,
            ErrorCode::Unsupported,
            ErrorCode::LimitExceeded,
            ErrorCode::Canceled,
            ErrorCode::SourceChanged,
            ErrorCode::PasswordRequired,
            ErrorCode::WrongPassword,
            ErrorCode::UnsafePath,
            ErrorCode::DestinationExists,
            ErrorCode::InsufficientSpace,
            ErrorCode::MemoryNeeded,
            ErrorCode::ChecksumMismatch,
            ErrorCode::ProviderUnavailable,
            ErrorCode::MissingPart,
            ErrorCode::Other,
            ErrorCode::Internal,
        ] {
            let status = ArcforgeStatus::from_code(code);
            assert_eq!(status as i32, code.number());
            let name = ArcforgeStatus::name(status as i32).to_str().unwrap();
            assert_eq!(
                name.trim_start_matches("ARCFORGE_STATUS_")
                    .to_ascii_lowercase(),
                code.name()
            );
        }
        assert_eq!(ArcforgeStatus::name(0), c"ARCFORGE_STATUS_OK");
        assert_eq!(ArcforgeStatus::name(12345), c"ARCFORGE_STATUS_UNKNOWN");
    }

    #[test]
    fn zero_limits_are_no_limits() {
        assert_eq!(ArcforgeLimits::default().to_limits(), Limits::default());
        let limits = ArcforgeLimits {
            max_output_bytes: 10,
            timeout_ms: 1500,
            ..ArcforgeLimits::default()
        }
        .to_limits();
        assert_eq!(limits.max_output_bytes, Some(10));
        assert_eq!(limits.timeout, Some(Duration::from_millis(1500)));
        assert_eq!(limits.max_entries, None);
    }

    /// A link stored with a target outside the archive is a warning of
    /// the call, which the job keeps until its next call.
    #[test]
    #[cfg(unix)]
    fn create_keeps_its_warnings_in_the_job() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("input");
        std::fs::create_dir(&input).unwrap();
        std::fs::write(input.join("readme.txt"), b"hello\n").unwrap();
        std::os::unix::fs::symlink("/etc/hosts", input.join("hosts")).unwrap();
        let job = ArcforgeJob::new();
        let archive = directory.path().join("links.zip");
        let created = create(
            &job,
            &[input.to_str().unwrap()],
            archive.to_str().unwrap(),
            ArcforgeFormat::Zip as u32,
            -1,
            None,
        )
        .unwrap();
        // The structure cannot grow within an ABI version, so `files`
        // counts the link too.
        assert_eq!((created.files, created.folders), (2, 1));
        assert_eq!(job.warning_count(), 1);
        let warning = job.warnings.lock().unwrap()[0].to_str().unwrap().to_owned();
        assert!(
            warning.starts_with("\"input/hosts\" is a link to the absolute path \"/etc/hosts\"."),
            "{warning}"
        );
        assert!(!job.warning(0).is_null());
        assert!(job.warning(1).is_null());
        job.set_warnings(&[]);
        assert_eq!(job.warning_count(), 0);
    }

    /// A save keeps its warnings too, such as that of the archive of an app.
    #[test]
    fn a_save_keeps_its_warnings_in_the_job() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("app.asar");
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/asar/app.asar");
        std::fs::copy(fixture, &path).unwrap();
        let job = ArcforgeJob::new();
        let archive = open(&job.job(), path.to_str().unwrap(), None).unwrap();
        let copies = ["renamed.asar", "smaller.asar"].map(|name| directory.path().join(name));
        let [renamed, smaller] = copies.each_ref().map(|path| path.to_str());
        // The first entry is a folder with one program in it.
        archive.rename(&job, 0, "programs", renamed).unwrap();
        assert_eq!(job.warning_count(), 1);
        job.set_warnings(&[]);
        archive.delete(&job, &[0, 1], smaller).unwrap();
        assert_eq!(job.warning_count(), 1);
        let warning = job.warnings.lock().unwrap()[0].to_str().unwrap().to_owned();
        assert!(
            warning.starts_with("“app.asar” belongs to an app."),
            "{warning}"
        );
    }

    #[test]
    fn the_job_keeps_the_message_of_its_last_failure() {
        let job = ArcforgeJob::new();
        job.set_message("a\0b");
        let message = job.message.lock().unwrap().clone();
        assert_eq!(message.to_str().unwrap(), "a\\0b");
    }
}
