//! Write a new RAR archive from a confirmed disk-input plan (#83).
//!
//! rars writes the archive into the same private stage beside the
//! destination as a new ZIP or stream. It pulls each file through
//! [`VerifiedFile`], so a file that changes while it is read is refused, and
//! the CRC-32 of the bytes it read is kept. The stage is then decoded with
//! rars, which checks every member against its stored checksum, and each
//! member must give back the size and CRC-32 that were read from disk. Only
//! then is the stage opened as the new document and linked to the chosen
//! name.
//!
//! The ZIP write limits do not apply, as for a stream: the inputs are the
//! user's own files, the work has no time or size limit, reports progress
//! and stops when cancelled.

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::RangeInclusive;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use crc32fast::Hasher;
use rars::{
    ArchiveReadOptions, ArchiveReader, ArchiveVersion, Builder, CompressionTuning, EntrySource,
    ExtractionDecision, ExtractionErrorAction, ReadCancellation, Timestamp, WriteProgress,
    WriteProgressEvent, WriterResources,
};
use same_file::Handle;
use serde::Serialize;

use super::super::destination::DestinationParent;
use super::super::metadata_policy::{
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope,
};
use super::super::provider::{StagingZip, VerifiedFile, check_zip_destination, verify_directory};
use super::super::registry::{ArchiveProvider, ProviderSource, snapshot_id};
use super::super::{
    ArchiveCapabilities, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot,
    CancellationToken, CreatePhase, CreateProgress, CreateReport, CreatedArchive, FilenamePolicy,
    InputAction, NewArchiveEncryption, NewArchiveInputs, StagedInput,
};
use super::{DICTIONARY_LIMIT, RarProvider, map_error};

/// The RAR format a new archive is written in.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RarVersion {
    /// RAR 5, read by RAR and WinRAR 5 and later, 7-Zip and current
    /// libarchive.
    #[default]
    Rar5,
    /// The RAR 2.9 to 4 format, for readers that predate RAR 5.
    Rar4,
}

impl RarVersion {
    pub const ALL: [Self; 2] = [Self::Rar5, Self::Rar4];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Rar5 => "RAR 5",
            Self::Rar4 => "RAR 4",
        }
    }

    /// The codec its compressed entries report.
    pub const fn codec(self) -> &'static str {
        match self {
            Self::Rar5 => "rar5",
            Self::Rar4 => "rar29",
        }
    }

    const fn archive_version(self) -> ArchiveVersion {
        match self {
            Self::Rar5 => ArchiveVersion::Rar50,
            Self::Rar4 => ArchiveVersion::Rar29,
        }
    }
}

/// RAR's levels, as `rar -m0` to `-m5` number them.
pub const RAR_LEVELS: RangeInclusive<u8> = 0..=5;
/// The level RAR uses when none is given.
pub const RAR_DEFAULT_LEVEL: u8 = 3;
/// ArcForge's choice past RAR's Best, for RAR 5 only: rars's own search at
/// level 5, which packs a little smaller than RAR's Best at several times
/// its time. The archive records level 5, as RAR has no higher one.
pub const RAR_SMALLEST_LEVEL: u8 = 6;
/// The choice that offers [`RAR_SMALLEST_LEVEL`], saying what it costs.
pub const RAR_SMALLEST_CHOICE: &str = "Smallest (slower than RAR)";
const LEVEL_NAMES: [&str; 7] = [
    "Store", "Fastest", "Fast", "Normal", "Good", "Best", "Smallest",
];

/// What a person who opens a solid RAR 4 archive with a program built on
/// libarchive gets, kept in one place so the GUI and the CLI say the same
/// and a libarchive release changes one string (#404).
pub const SOLID_RAR4_WARNING: &str = "Programs built on libarchive, such as tar on Windows, cannot open solid RAR 4 archives. No released libarchive reads them; a fix is proposed in libarchive pull request 3936. RAR 5, or RAR 4 without solid compression, avoids this.";

/// The format, level and packing of a new RAR archive.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct RarWriteOptions {
    pub version: RarVersion,
    /// 0 stores the files; 1 to 5 compress, from fastest to smallest, as
    /// RAR's levels do. [`RAR_SMALLEST_LEVEL`] packs RAR 5 smaller still.
    pub level: u8,
    /// Compress the files as one stream, so similar files pack smaller and
    /// extracting one file decodes the files before it.
    pub solid: bool,
}

impl Default for RarWriteOptions {
    fn default() -> Self {
        Self {
            version: RarVersion::Rar5,
            level: RAR_DEFAULT_LEVEL,
            solid: false,
        }
    }
}

impl RarWriteOptions {
    /// RAR's name for a level: Store, Fastest, Fast, Normal, Good or Best,
    /// or Smallest for [`RAR_SMALLEST_LEVEL`].
    pub fn level_name(level: u8) -> Option<&'static str> {
        LEVEL_NAMES.get(usize::from(level)).copied()
    }

    /// The levels a format offers: RAR's, and Smallest for RAR 5. RAR 4 has
    /// only RAR's own search.
    pub const fn levels(version: RarVersion) -> RangeInclusive<u8> {
        match version {
            RarVersion::Rar5 => *RAR_LEVELS.start()..=RAR_SMALLEST_LEVEL,
            RarVersion::Rar4 => RAR_LEVELS,
        }
    }

    /// The level rars packs at and the trade of size for time it makes
    /// there: RAR's own at RAR's levels (#399, #403), rars's own ladder for
    /// Smallest.
    const fn packing(&self) -> (u8, CompressionTuning) {
        if self.level == RAR_SMALLEST_LEVEL {
            (5, CompressionTuning::Rars)
        } else {
            (self.level, CompressionTuning::RarLike)
        }
    }

    /// Stored files are not compressed, so they have no stream to share.
    pub const fn solid_stream(&self) -> bool {
        self.solid && self.level != 0
    }

    /// "RAR 5 · Normal · Solid".
    pub fn summary(&self) -> String {
        let level = Self::level_name(self.level).unwrap_or("Unknown level");
        if self.solid_stream() {
            format!("{} · {level} · Solid", self.version.name())
        } else {
            format!("{} · {level}", self.version.name())
        }
    }

    /// A warning about who cannot open the result, shown with the choice.
    pub fn warning(&self) -> Option<&'static str> {
        (self.version == RarVersion::Rar4 && self.solid_stream()).then_some(SOLID_RAR4_WARNING)
    }
}

const CREATE_RULES: &[MetadataRule] = &[
    MetadataRule {
        field: MetadataField::ModificationTime,
        action: MetadataAction::Preserve,
        description: "RAR 5 stores it to the nanosecond. RAR 4 stores local time in 2-second steps, from 1980 to 2107; a time outside that range is left out.",
    },
    MetadataRule {
        field: MetadataField::Permissions,
        action: MetadataAction::Preserve,
        description: "Unix permission bits; the archive records Unix as the system that made it.",
    },
    MetadataRule {
        field: MetadataField::OtherTimes,
        action: MetadataAction::Drop,
        description: "Creation and access times are not stored.",
    },
    MetadataRule {
        field: MetadataField::OwnershipAndAcls,
        action: MetadataAction::Drop,
        description: "Not stored.",
    },
    MetadataRule {
        field: MetadataField::ExtendedAttributesAndResourceForks,
        action: MetadataAction::Drop,
        description: "Not stored.",
    },
    MetadataRule {
        field: MetadataField::LinksAndSpecialFiles,
        action: MetadataAction::Unsupported,
        description: "Links and special files are skipped in the review.",
    },
];

pub const RAR_CREATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Create,
    "Each entry keeps its modification time and Unix permissions. Ownership, other times and extended attributes are not stored.",
    &[MetadataRuleGroup {
        scope: MetadataScope::DiskInputs,
        rules: CREATE_RULES,
    }],
);

/// Check a confirmed plan and the RAR options before choosing an output.
pub fn check_rar_creation(
    inputs: &NewArchiveInputs,
    options: &RarWriteOptions,
    skip_problems: bool,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    planned(inputs, options, skip_problems, cancel).map(|_| ())
}

pub(in crate::archive) fn new_rar_destination(
    destination: &Path,
) -> Result<DestinationParent, ArchiveError> {
    let target = DestinationParent::open_file(
        destination,
        "choose a RAR filename under an existing parent",
    )?;
    check_zip_destination(&target)?;
    Ok(target)
}

/// One planned entry: its name in the archive and its disk input.
struct Planned<'a> {
    name: &'a str,
    input: &'a StagedInput,
}

fn planned<'a>(
    inputs: &'a NewArchiveInputs,
    options: &RarWriteOptions,
    skip_problems: bool,
    cancel: &CancellationToken,
) -> Result<Vec<Planned<'a>>, ArchiveError> {
    cancel.check()?;
    if !RarWriteOptions::levels(options.version).contains(&options.level) {
        return Err(ArchiveError::Unsupported(
            if options.level == RAR_SMALLEST_LEVEL {
                "Smallest packs RAR 5 only; RAR 4 has RAR's levels 0 through 5".to_owned()
            } else {
                format!(
                    "RAR level must be {} through {}, or {RAR_SMALLEST_LEVEL} (Smallest) for RAR 5",
                    RAR_LEVELS.start(),
                    RAR_LEVELS.end()
                )
            },
        ));
    }
    if !skip_problems
        && let Some(problem) = inputs.preview().problems().next()
        && let InputAction::Skip { reason } = &problem.action
    {
        return Err(ArchiveError::InputUnavailable {
            path: problem.source.as_ref().map_or_else(
                || problem.path.clone(),
                |path| path.to_string_lossy().into_owned(),
            ),
            reason: reason.to_string(),
        });
    }
    let planned: Vec<_> = inputs
        .staged()
        .map(|(name, input)| Planned {
            name: name.trim_end_matches('/'),
            input,
        })
        .collect();
    // As for a ZIP, a review with no inputs makes an empty archive, but a
    // review whose every input was skipped makes nothing.
    if planned.is_empty() && inputs.preview().summary().skipped > 0 {
        return Err(ArchiveError::Unsupported(
            "none of the selected inputs can be added; review the input plan".into(),
        ));
    }
    Ok(planned)
}

/// What the writer's threads share with the caller's.
struct Shared {
    cancel: CancellationToken,
    /// The first input error; the writer only sees a generic I/O error.
    failure: Mutex<Option<ArchiveError>>,
    /// Input bytes read, for progress. A file read twice counts twice.
    read: AtomicU64,
    /// Files read to their checked end at least once.
    finished: AtomicU64,
    /// The CRC-32 of each planned file, from its first complete read.
    crc32: Mutex<Vec<Option<u32>>>,
    /// The change time each planned file had when rars first opened it.
    /// Every later opening must find the same one, so all the bytes rars
    /// read come from one unchanged file, however it seeks.
    opened: Mutex<Vec<Option<ChangeTime>>>,
}

/// A file's change time where the platform has one.
type ChangeTime = Option<(i64, i64)>;

impl Shared {
    fn fail(&self, error: ArchiveError) -> io::Error {
        let message = error.to_string();
        let mut failure = self.failure.lock().unwrap_or_else(PoisonError::into_inner);
        failure.get_or_insert(error);
        io::Error::other(message)
    }

    fn take_failure(&self) -> Option<ArchiveError> {
        self.failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Check that `file` is the same unchanged file as at the first opening.
    fn opened(&self, index: usize, file: &VerifiedFile, input: &StagedInput) -> io::Result<()> {
        let mut values = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        let first = values[index].get_or_insert(file.change_time());
        if *first == file.change_time() {
            Ok(())
        } else {
            drop(values);
            Err(self.fail(changed(input)))
        }
    }

    /// Keep the CRC-32 of a complete read. Reading the file again must give
    /// the same bytes.
    fn finish(&self, index: usize, crc32: u32, input: &StagedInput) -> io::Result<()> {
        let mut values = self.crc32.lock().unwrap_or_else(PoisonError::into_inner);
        match values[index] {
            None => {
                values[index] = Some(crc32);
                self.finished.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
            Some(earlier) if earlier == crc32 => Ok(()),
            Some(_) => {
                drop(values);
                Err(self.fail(changed(input)))
            }
        }
    }
}

fn changed(input: &StagedInput) -> ArchiveError {
    ArchiveError::InputUnavailable {
        path: input.source.to_string_lossy().into_owned(),
        reason: "changed after it was added; add it again to save its current content".into(),
    }
}

/// A planned file as rars reads it. A read from the start to the end in order
/// gives the file's CRC-32; rars also samples large files to see whether
/// they compress, which seeks.
struct InputReader {
    file: VerifiedFile,
    input: Arc<StagedInput>,
    index: usize,
    position: u64,
    reported: bool,
    shared: Arc<Shared>,
}

impl Read for InputReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Err(error) = self.shared.cancel.check() {
            return Err(self.shared.fail(error));
        }
        let count = self
            .file
            .read(&self.input, buffer)
            .map_err(|error| self.shared.fail(error))?;
        if count == 0
            && let (Some(crc32), false) = (self.file.crc32(), self.reported)
        {
            self.reported = true;
            self.shared.finish(self.index, crc32, &self.input)?;
        }
        self.position += count as u64;
        self.shared.read.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }
}

impl Seek for InputReader {
    /// Reading on after a seek is checked at the end as any read is, but
    /// gives no CRC-32; the file's change time ties it to the other reads.
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
            SeekFrom::End(delta) => self.input.size.checked_add_signed(delta),
        };
        let Some(target) = target else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the start of a file being added",
            ));
        };
        self.file
            .seek_to(&self.input, target)
            .map_err(|error| self.shared.fail(error))?;
        self.position = target;
        Ok(target)
    }
}

/// Stops the writer when the caller cancels.
struct Watch(CancellationToken);

impl WriteProgress for Watch {
    fn report(&self, _event: WriteProgressEvent<'_>) {}

    fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }
}

fn modified(time: Option<SystemTime>) -> Option<Timestamp> {
    Timestamp::try_from(time?).ok()
}

fn builder(
    planned: &[Planned<'_>],
    options: &RarWriteOptions,
    encryption: Option<&NewArchiveEncryption>,
    shared: &Arc<Shared>,
) -> Result<Builder, ArchiveError> {
    let (level, tuning) = options.packing();
    let mut builder = Builder::new(options.version.archive_version())
        .compression_level(Some(level))
        .store(level == 0)
        .solid(options.solid_stream())
        .compression_tuning(tuning);
    if let Some(encryption) = encryption {
        // rars keeps its own copy of the bytes while it writes; it drops
        // the builder, and that copy, when the write ends. RAR 5 encrypts
        // with AES-256 and RAR 4 with AES-128, each with a password check
        // value only in RAR 5.
        builder = builder
            .password(Some(encryption.password.expose().to_vec()))
            .header_encryption(encryption.encrypt_names);
    }
    for (index, entry) in planned.iter().enumerate() {
        let input = entry.input;
        let name = entry.name.as_bytes().to_vec();
        let mtime = modified(input.modified);
        let added = if input.directory {
            let mode = Some(0o040_000 | input.mode);
            // A time the format cannot hold is left out, as the policy says.
            builder
                .add_directory(name.clone(), mtime, mode)
                .or_else(|_| builder.add_directory(name, None, mode))
        } else {
            let staged = Arc::new(input.clone());
            let shared = Arc::clone(shared);
            let source = EntrySource::from_opener(input.size, move || {
                let file = VerifiedFile::open(&staged).map_err(|error| shared.fail(error))?;
                shared.opened(index, &file, &staged)?;
                Ok(Box::new(InputReader {
                    file,
                    input: Arc::clone(&staged),
                    index,
                    position: 0,
                    reported: false,
                    shared: Arc::clone(&shared),
                }))
            });
            let mode = Some(0o100_000 | input.mode);
            builder
                .add_source(name.clone(), source.clone(), mtime, mode)
                .or_else(|_| builder.add_source(name, source, None, mode))
        };
        added.map_err(|error| ArchiveError::Unsupported(format!("{}: {error}", entry.name)))?;
    }
    Ok(builder)
}

/// Write the planned inputs as a new RAR archive at an unused `destination`,
/// verify the stage by decoding it, then publish it with an exclusive link.
/// There is no time limit: progress reports each phase, and cancellation
/// stops the work and removes the stage.
pub fn create_rar(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &RarWriteOptions,
    encryption: Option<&NewArchiveEncryption>,
    skip_problems: bool,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let password = encryption.map(|encryption| &encryption.password);
    let planned = planned(inputs, options, skip_problems, cancel)?;
    let target = new_rar_destination(destination)?;
    for entry in planned.iter().filter(|entry| entry.input.directory) {
        verify_directory(entry.input)?;
    }
    let files = planned
        .iter()
        .filter(|entry| !entry.input.directory)
        .count();
    let folders = planned.len() - files;
    let shared = Arc::new(Shared {
        cancel: cancel.clone(),
        failure: Mutex::new(None),
        read: AtomicU64::new(0),
        finished: AtomicU64::new(0),
        crc32: Mutex::new(vec![None; planned.len()]),
        opened: Mutex::new(vec![None; planned.len()]),
    });
    let builder = builder(&planned, options, encryption, &shared)?;
    let bytes_total = inputs.preview().summary().bytes;
    let staging = StagingZip::new(&target)?;
    let (file, written_identity) = staging.create_file()?;
    let mut file = file.into_std();
    let mut sample = CreateProgress {
        phase: CreatePhase::Writing,
        entries_done: 0,
        entries_total: planned.len() as u64,
        bytes_done: 0,
        bytes_total,
    };
    progress(sample);
    let mut resources = WriterResources::default();
    if let Some(parent) = target
        .path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        // A spool goes beside the output, never into a small temporary
        // file system.
        resources = resources.with_temp_dir(parent);
    }
    let watch = Watch(cancel.clone());
    let written = std::thread::scope(|scope| {
        let (done, finished) = mpsc::channel::<()>();
        let writer = scope.spawn(|| {
            let result = builder.write_to_file(&mut file, &resources, Some(&watch));
            // The builder holds rars's copy of the password; drop it now.
            drop(builder);
            drop(done);
            result
        });
        while let Err(mpsc::RecvTimeoutError::Timeout) =
            finished.recv_timeout(Duration::from_millis(100))
        {
            sample.bytes_done = shared.read.load(Ordering::Relaxed).min(bytes_total);
            sample.entries_done = folders as u64 + shared.finished.load(Ordering::Relaxed);
            progress(sample);
        }
        writer
            .join()
            .unwrap_or(Err(rars::Error::InvalidArgument("the RAR writer panicked")))
    });
    if let Some(error) = shared.take_failure() {
        return Err(error);
    }
    cancel.check()?;
    written.map_err(|error| match map_error(&error, None) {
        ArchiveError::InvalidArchive(message) => {
            ArchiveError::Io(format!("the RAR archive could not be written: {message}"))
        }
        other => other,
    })?;
    let expected = expected_files(&planned, &shared, cancel)?;
    sample.bytes_done = bytes_total;
    sample.entries_done = planned.len() as u64;
    progress(sample);
    crate::durable::sync_all(&file)?;
    let bytes_written = file.metadata()?.len();
    let identity = Handle::from_file(staging.open_file()?)?;
    if identity != written_identity {
        return Err(ArchiveError::DestinationChanged);
    }
    drop(written_identity);
    drop(file);

    sample.phase = CreatePhase::Verifying;
    sample.entries_done = 0;
    sample.bytes_done = 0;
    progress(sample);
    let mut staged = staging.open_file()?;
    if Handle::from_file(staged.try_clone()?)? != identity {
        return Err(ArchiveError::DestinationChanged);
    }
    verify(
        &staged,
        &planned,
        &expected,
        password,
        cancel,
        &mut |done, bytes| {
            sample.entries_done = done;
            sample.bytes_done = bytes;
            progress(sample);
        },
    )?;
    // Open the verified stage under its new name before publishing, as the
    // ZIP writer does, so nothing after publication can fail or be cancelled.
    staged.rewind()?;
    let snapshot = open_created(
        ProviderSource {
            path: target.path.clone(),
            file: staged,
        },
        password,
        cancel,
    )?;

    sample.phase = CreatePhase::Publishing;
    sample.entries_done = planned.len() as u64;
    progress(sample);
    cancel.check()?;
    staging.publish(&identity)?;
    let warning = target.sync_parent().err().map(|error| {
        format!("the new archive is published, but flushing its folder entry failed: {error}")
    });
    drop(staging);
    Ok(CreatedArchive {
        report: CreateReport {
            destination: target.path.to_string_lossy().into_owned(),
            format: if options.version == RarVersion::Rar5 {
                "rar5".into()
            } else {
                "rar4".into()
            },
            files,
            folders,
            skipped: inputs.preview().summary().skipped,
            bytes_written,
            post_commit_warnings: warning.into_iter().collect(),
        },
        metadata_policy: RAR_CREATE_POLICY,
        snapshot,
    })
}

/// The size and CRC-32 each planned file must decode to. An empty file
/// may never be opened by the writer, so it is checked here.
fn expected_files(
    planned: &[Planned<'_>],
    shared: &Shared,
    cancel: &CancellationToken,
) -> Result<Vec<Option<u32>>, ArchiveError> {
    let mut values = shared
        .crc32
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let opened = shared
        .opened
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let mut buffer = vec![0_u8; 64 * 1024];
    for ((entry, value), first) in planned.iter().zip(&mut values).zip(opened) {
        cancel.check()?;
        if entry.input.directory || value.is_some() {
            continue;
        }
        if entry.input.size != 0 && first.is_none() {
            return Err(ArchiveError::Io(format!(
                "the RAR writer did not read {}",
                entry.name
            )));
        }
        // An empty file, or one rars read only in parts, is read here once
        // more; it must still be the file rars read.
        let mut file = VerifiedFile::open(entry.input)?;
        if first.is_some_and(|first| first != file.change_time()) {
            return Err(changed(entry.input));
        }
        while file.read(entry.input, &mut buffer)? != 0 {
            cancel.check()?;
        }
        *value = file.crc32();
    }
    Ok(values)
}

/// What one member decoded to.
#[derive(Default)]
struct Decoded {
    size: u64,
    hasher: Hasher,
}

struct DecodedWriter(Rc<RefCell<Decoded>>);

/// The planned index of the member being decoded, and what it gave so far.
type Current = Option<(usize, Rc<RefCell<Decoded>>)>;

impl Write for DecodedWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let mut decoded = self.0.borrow_mut();
        decoded.size += buffer.len() as u64;
        decoded.hasher.update(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Decode the whole stage with rars and compare it with the plan: the same
/// entries in the same order, and every file the size and CRC-32 that was
/// read from disk.
fn verify(
    staged: &File,
    planned: &[Planned<'_>],
    expected: &[Option<u32>],
    password: Option<&ArchivePassword>,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), ArchiveError> {
    let mismatch =
        |what: String| ArchiveError::InvalidArchive(format!("the written RAR archive {what}"));
    let token = ReadCancellation::from_flag(cancel.shared_flag());
    let mut read = ArchiveReadOptions::new().with_cancellation(&token);
    read.password = password.map(ArchivePassword::expose);
    let archive = ArchiveReader::read_reader_with_options(staged.try_clone()?, read)
        .map_err(|error| map_error(&error, None))?;
    if let Some(member) = archive
        .members()
        .find(|member| member.meta.is_encrypted != password.is_some() && !member.meta.is_directory)
    {
        return Err(mismatch(format!(
            "does not encrypt {} as planned",
            String::from_utf8_lossy(&member.meta.name)
        )));
    }
    let members: Vec<_> = archive.members().collect();
    if members.len() != planned.len() {
        return Err(mismatch(format!(
            "has {} entries instead of {}",
            members.len(),
            planned.len()
        )));
    }
    for (member, entry) in members.iter().zip(planned) {
        if member.meta.is_directory != entry.input.directory
            || member.meta.name != entry.name.as_bytes()
            || (!entry.input.directory && member.meta.unpacked_size != entry.input.size)
        {
            return Err(mismatch(format!("does not list {} as planned", entry.name)));
        }
    }
    let current: Rc<RefCell<Current>> = Rc::default();
    let mut next = 0;
    let mut done = 0_u64;
    let mut bytes = 0_u64;
    let mut failure: Option<ArchiveError> = None;
    let check = |current: &mut Current,
                 done: &mut u64,
                 bytes: &mut u64|
     -> Result<(), ArchiveError> {
        let Some((index, decoded)) = current.take() else {
            return Ok(());
        };
        let decoded = Rc::try_unwrap(decoded)
            .map(RefCell::into_inner)
            .unwrap_or_else(|shared| std::mem::take(&mut shared.borrow_mut()));
        let entry = &planned[index];
        if decoded.size != entry.input.size || Some(decoded.hasher.finalize()) != expected[index] {
            return Err(mismatch(format!(
                "does not decode {} to the selected file",
                entry.name
            )));
        }
        *done += 1;
        *bytes += entry.input.size;
        Ok(())
    };
    let mut extract = ArchiveReadOptions::new()
        .with_cancellation(&token)
        .with_solid_skip_budget(u64::MAX)
        .with_rar50_dictionary_size_limit(DICTIONARY_LIMIT);
    extract.password = password.map(ArchivePassword::expose);
    let result = archive.extract_with_control_and_errors(
        extract,
        |member| {
            if let Err(error) = check(&mut current.borrow_mut(), &mut done, &mut bytes) {
                failure.get_or_insert(error);
                return Ok(ExtractionDecision::Stop);
            }
            progress(done, bytes);
            let index = next;
            next += 1;
            if member.meta.is_directory {
                done += 1;
                return Ok(ExtractionDecision::Skip);
            }
            let decoded = Rc::new(RefCell::new(Decoded::default()));
            *current.borrow_mut() = Some((index, Rc::clone(&decoded)));
            Ok(ExtractionDecision::Extract(Box::new(DecodedWriter(
                decoded,
            ))))
        },
        |_member, _error| Ok(ExtractionErrorAction::Abort),
    );
    result.map_err(|error| match map_error(&error, None) {
        ArchiveError::InvalidArchive(message) => mismatch(format!("cannot be read: {message}")),
        other => other,
    })?;
    if let Some(error) = failure {
        return Err(error);
    }
    check(&mut current.borrow_mut(), &mut done, &mut bytes)?;
    if next != planned.len() {
        return Err(mismatch("ends before its last entry".into()));
    }
    progress(done, bytes);
    Ok(())
}

/// Open the verified stage as the document the caller shows.
fn open_created(
    source: ProviderSource,
    password: Option<&ArchivePassword>,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let path = source.path.clone();
    // ArcForge wrote and decoded this archive itself, so the listing limits
    // for archives from elsewhere would only refuse a large one after all
    // the work was done.
    let limits = ArchiveLimits {
        max_entries: u64::MAX,
        max_central_directory_bytes: u64::MAX,
        max_metadata_bytes: u64::MAX,
        max_read_bytes: u64::MAX,
        operation_timeout: std::time::Duration::MAX,
        ..ArchiveLimits::default()
    };
    let policy = FilenamePolicy::default();
    let opened = RarProvider.open(source, &policy, &limits, cancel, password)?;
    let descriptor = RarProvider.descriptor();
    let format = descriptor
        .variants
        .iter()
        .find(|variant| variant.id == opened.format)
        .cloned()
        .ok_or_else(|| ArchiveError::Unsupported("no descriptor for the written RAR".into()))?;
    Ok(ArchiveSnapshot::from_parts(
        snapshot_id()?,
        path,
        opened.metadata_revision,
        opened.contents,
        policy,
        ArchiveCapabilities::new(&descriptor, format).with_disabled(&opened.disabled),
        Arc::clone(&opened.session),
    ))
}
