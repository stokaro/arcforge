//! RAR 1.3 to 7 through ArcForge's copy of rars (#83).
//!
//! The decision and its evidence are in `docs/decisions/rar-provider.md` and
//! `docs/verification/rars-evaluation.md`; the copy and its changes are in
//! `docs/reference/rars.md`. [`RarProvider`] opens every RAR generation
//! rars reads: RAR 1.3/1.4, RAR 1.5 to 4.x (one format, written by RAR 2.9
//! and later as "RAR 4") and RAR 5 and 7. Parsing reads the signature and
//! the headers; payloads are read only for preview, extraction and test.
//!
//! One entry stands for each file header, in archive order, so the entry ID
//! is the member's index in rars. Names come from the format: RAR 5 stores
//! UTF-8, RAR 1.5 to 4 stores either a Unicode name or bytes in the
//! creator's code page. Legacy bytes decode with the encoding rars detects
//! from all names in the archive and stay provisional until the user
//! confirms them, as ZIP names do.
//!
//! Extraction and test stream the selected members in archive order through
//! one decoder session, so a solid archive is decoded once from its start
//! rather than once per member. See [`stream`].
//!
//! Save deletes and renames entries and changes the archive comment by
//! writing the archive again with rars; see [`rewrite`].

mod create;
#[cfg(test)]
mod damaged_preview_tests;
#[cfg(test)]
mod encrypted_edit_tests;
#[cfg(test)]
mod header_encrypted_tests;
#[cfg(test)]
pub(in crate::archive) mod key_derivation_tests;
mod levels;
#[cfg(test)]
mod levels_tests;
mod options;
mod padding;
#[cfg(test)]
mod password_tests;
mod recovery;
#[cfg(test)]
mod recovery_tests;
mod reports;
mod rewrite;
#[cfg(test)]
mod rewrite_tests;
#[cfg(test)]
mod sfx_tests;
#[cfg(test)]
mod split_tests;
mod stream;
#[cfg(test)]
pub(in crate::archive) use stream::test_hooks as stream_test_hooks;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod volume_tests;
mod volumes;

pub use create::{check_rar_creation, create_rar, volume_file_name};
pub(in crate::archive) use create::{new_rar_destination, volume_names_taken};
pub use options::{
    RAR_CREATE_POLICY, RAR_DEFAULT_LEVEL, RAR_LEVELS, RAR_RECOVERY_RECORDS, RAR_RECOVERY_VOLUMES,
    RAR_RECOVERY_VOLUMES_NEED_SET, RAR_SMALLEST_CHOICE, RAR_SMALLEST_LEVEL, RAR_VOLUME_SIZES,
    RAR4_ENCRYPTED_VOLUMES, RAR4_RECOVERY_RECORD_VOLUMES, RarRecoveryVolumes, RarVersion,
    RarWriteOptions, SOLID_RAR4_WARNING, volume_size_label,
};
pub use recovery::{
    check_rar_volume_set, rebuild_rar_volume_set, recovery_volumes_beside, repair_rar,
};
#[cfg(target_os = "macos")]
pub use recovery::{rebuild_reviewed_set, repair_open_rar, review_rar_volume_set};
pub use reports::{
    CheckedRecoveryVolume, CheckedVolume, RebuildReport, RepairReport, VolumeCondition,
    VolumeSetCheck,
};
#[cfg(target_os = "macos")]
pub use reports::{ReviewedRebuild, VolumeReview};
pub use volumes::first_volume_of;

use std::borrow::Cow;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use same_file::Handle;

use rars::filename::LegacyNameEncoding;
use rars::{
    Archive, ArchiveFamily, ArchiveMember, ArchiveMemberDetail, ArchiveMemberHash,
    ArchiveReadOptions, ErrorKind, ExtractionErrorAction, KeyCache, KeyDerivationProgress,
    ReadCancellation,
};
use sha2::{Digest, Sha256};

use super::extraction::damaged::unread;
use super::metadata_policy::{MetadataOperation, MetadataPolicy};
use super::registry::{
    ArchiveContents, ArchivePlacement, ArchiveProvider, ArchiveSession, OpenedArchive,
    ProgramArchive, ProgramSearch, ProviderSource, WrittenArchive,
};
use super::source::SidecarAccess;
use super::zip_metadata::policy::{EXTRACT_DEFAULT, EXTRACT_SELECTED, EXTRACT_SHARED};
use super::{
    ArchiveCapability, ArchiveEdits, ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword,
    ArchiveStream, CancellationToken, DecoderMemory, EntryAccess, EntryChecksum, EntryFacts,
    EntryId, EntryKind, EntryLink, FilenameChoice, FilenameEncoding, FilenamePolicy,
    FormatCapabilities, FormatDetail, ModifiedTime, NameProvenance, NameResolution, NameState,
    OpenPhase, OpenProgress, OpenProgressSink, PasswordEvidence, PasswordStatus,
    ProviderDescriptor, ProviderMetadataProperties, Publication, RecoveryData, ReviewRewrite,
    RewriteMetadataPreview, StreamLimits, UnsupportedLayout,
};

/// The provider ID in descriptors and support records.
pub const RAR_PROVIDER: &str = "rars";
/// The version of the rars build ArcForge pins, from the `arcforge` branch
/// of stokaro/rars, as its `crates/rars/Cargo.toml` declares it.
pub const RARS_VERSION: &str = "0.13.7+arcforge";
/// The format ID in descriptors and support records.
pub const RAR_FORMAT: &str = "rar";

/// The codec IDs entries report, one per RAR compression generation.
pub const RAR_CODECS: &[&str] = &["stored", "rar13", "rar15", "rar20", "rar29", "rar5", "rar7"];

const SIGNATURE_RAR13: &[u8] = b"RE~^";
const SIGNATURE_RAR15: &[u8] = b"Rar!\x1a\x07\x00";
const SIGNATURE_RAR5: &[u8] = b"Rar!\x1a\x07\x01\x00";

const OPERATIONS: &[ArchiveCapability] = &[
    ArchiveCapability::Create,
    ArchiveCapability::List,
    ArchiveCapability::Info,
    ArchiveCapability::Preview,
    ArchiveCapability::Extract,
    ArchiveCapability::Test,
    ArchiveCapability::Hash,
    ArchiveCapability::ReinterpretNames,
    ArchiveCapability::Delete,
    ArchiveCapability::Rename,
    ArchiveCapability::EditComment,
    ArchiveCapability::SaveCopy,
    ArchiveCapability::ReplaceArchive,
    ArchiveCapability::Repair,
];

const RAR_EXTRACT_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Files and folders get the times of the archive and, from an archive made on Unix, its permissions, less the umask. Comments, recovery records and other RAR metadata stay in the archive.",
    &[EXTRACT_DEFAULT, EXTRACT_SHARED],
);

const RAR_EXTRACT_WITH_METADATA_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::ExtractWithMetadata,
    "Modification times, and POSIX modes from archives made on Unix, can be restored. Comments, recovery records and other RAR metadata stay in the archive.",
    &[EXTRACT_SELECTED, EXTRACT_SHARED],
);

pub(super) struct RarProvider;

fn variant() -> FormatCapabilities {
    let codecs: Vec<String> = RAR_CODECS.iter().map(|&codec| codec.to_owned()).collect();
    FormatCapabilities {
        id: RAR_FORMAT.into(),
        label: "RAR".into(),
        extension: "rar".into(),
        operations: OPERATIONS.to_vec(),
        preview_compression: codecs.clone(),
        extraction_compression: codecs,
        write_compression: ["stored", RarVersion::Rar4.codec(), RarVersion::Rar5.codec()]
            .map(str::to_owned)
            .to_vec(),
        // Encrypted entries and headers open with the session's password
        // (#49).
        encrypted_content: true,
        // A volume set opens from any of its volumes, which are found by
        // name beside it or chosen by the user (#84).
        multi_disk: true,
        write_encryption: ["aes-256", "aes-128"].map(str::to_owned).to_vec(),
        encrypted_headers: true,
        solid_streams: true,
        metadata_policies: vec![
            RAR_CREATE_POLICY,
            rewrite::RAR_REWRITE_POLICY,
            RAR_EXTRACT_POLICY,
            RAR_EXTRACT_WITH_METADATA_POLICY,
        ],
        write: true,
    }
}

impl ArchiveProvider for RarProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: RAR_PROVIDER.into(),
            version: RARS_VERSION.into(),
            variants: vec![variant()],
        }
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        prefix.starts_with(SIGNATURE_RAR5)
            || prefix.starts_with(SIGNATURE_RAR15)
            || prefix.starts_with(SIGNATURE_RAR13)
    }

    /// A self-extracting RAR is a Windows, Linux or macOS program with the
    /// archive after it (#423).
    fn recognizes_after_program(&self, prefix: &[u8]) -> bool {
        super::diagnosis::program_kind(prefix).is_some()
    }

    fn meters_reads(&self) -> bool {
        true
    }

    fn open(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_at(source, policy, limits, cancel, None, password)
    }

    fn open_with_progress(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_found(
            source,
            policy,
            (limits, cancel),
            None,
            password,
            progress,
            None,
        )?
        .ok_or_else(no_archive_after_program)
    }

    fn open_after_program(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        let progress = OpenProgressSink::default();
        self.open_found(
            source,
            policy,
            (limits, cancel),
            None,
            password,
            &progress,
            None,
        )
    }

    fn open_after_program_with_progress(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        self.open_found(
            source,
            policy,
            (limits, cancel),
            None,
            password,
            progress,
            None,
        )
    }

    /// A volume of a set opens the whole set, its other volumes resolved
    /// through `sidecars` (#84). The open fails when the archive is not
    /// there: a file that does not start with one and has none after a
    /// program keeps the registry's diagnosis.
    fn open_with_sidecars(
        &self,
        source: ProviderSource,
        placement: ArchivePlacement,
        sidecars: Option<&SidecarAccess>,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        // Where detection found the archive after a program, the open
        // starts there and does not search the program again.
        let start = match placement {
            ArchivePlacement::AfterProgram { start } => start,
            ArchivePlacement::Whole => None,
        };
        let opened = self.open_found(
            source,
            policy,
            (limits, cancel),
            start,
            password,
            progress,
            sidecars,
        )?;
        match placement {
            ArchivePlacement::AfterProgram { .. } => Ok(opened),
            ArchivePlacement::Whole => opened.map(Some).ok_or_else(no_archive_after_program),
        }
    }

    /// The same search [`Self::open_after_program`] makes, for detection
    /// (#53): it reads the program's first 8 MiB and the candidate headers.
    fn locate_after_program(
        &self,
        file: &File,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<ProgramSearch, ArchiveError> {
        let token = ReadCancellation::from_flag(cancel.shared_flag());
        let options = ArchiveReadOptions::new()
            .with_cancellation(&token)
            .with_max_header_count(limits.max_entries.saturating_add(16))
            .with_max_header_bytes(limits.max_metadata_bytes);
        let read = Arc::new(AtomicU64::new(0));
        // Detection reports the scan; the candidates' headers it reads are
        // read again, with reports, when the archive opens.
        let archive = match after_program(
            &SharedFile::new(file.try_clone()?),
            &read,
            options,
            (limits, cancel),
            (progress, &OpenProgressSink::default()),
        ) {
            Ok(Some((_, start))) => ProgramArchive::At(start),
            Ok(None) => ProgramArchive::None,
            Err(ArchiveError::PasswordRequired { .. } | ArchiveError::WrongPassword { .. }) => {
                ProgramArchive::Encrypted
            }
            Err(error) => return Err(error),
        };
        Ok(ProgramSearch {
            bytes_read: read.load(Ordering::Relaxed),
            archive,
        })
    }
}

/// How many places that hold a RAR signature are tried after a program,
/// in order, before the file is taken for a program alone.
const PROGRAM_CANDIDATES: usize = 32;

/// The bytes the search after a program reads at a time, between checks
/// for cancellation and reports.
const SCAN_CHUNK: u64 = 64 * 1024;

/// A search after a program that reads more than this reports Detecting.
const SCAN_REPORTED: u64 = 1 << 20;

/// The archive rars reads from `file` when it starts at `start`, the bytes
/// before it hidden and padding after it left out: see [`padding::parse`].
///
/// `progress` receives how far into the archive the headers have been read.
fn parse_at(
    file: &SharedFile,
    start: u64,
    read: &Arc<AtomicU64>,
    options: ArchiveReadOptions<'_>,
    progress: &OpenProgressSink,
) -> Result<Archive, rars::Error> {
    let length = file
        .handle()
        .metadata()
        .ok()
        .map(|metadata| metadata.len().saturating_sub(start));
    let reporter = HeaderProgress::new(progress, length);
    let source = || Counted {
        file: file.clone(),
        read: Arc::clone(read),
        start,
        position: None,
        progress: reporter.clone(),
    };
    let result = padding::parse(source, options);
    // rars keeps the reader for later reads of the archive's data.
    reporter.stop();
    result
}

/// The archive in `file` and where it starts: at the start of the file, or
/// after a program, as in a self-extracting archive. `None` when the file
/// does not start with an archive and none follows a program.
fn locate(
    file: &SharedFile,
    read: &Arc<AtomicU64>,
    options: ArchiveReadOptions<'_>,
    (limits, cancel): (&ArchiveLimits, &CancellationToken),
    progress: &OpenProgressSink,
) -> Result<Option<(Archive, u64)>, ArchiveError> {
    let mut reader = file.handle().try_clone()?;
    reader.rewind()?;
    let mut head = Vec::with_capacity(SIGNATURE_RAR5.len());
    (&mut reader)
        .take(SIGNATURE_RAR5.len() as u64)
        .read_to_end(&mut head)?;
    read.fetch_add(head.len() as u64, Ordering::Relaxed);
    if rars::detect_archive_family(&head).is_some() {
        // As before #423: after a RAR 1.3 signature at the start, rars still
        // looks for a later RAR 1.5 or RAR 5 one, which takes precedence.
        let archive = parse_at(file, 0, read, options, progress)
            .map_err(|error| map_header_error(&file.handle(), 0, &error, read))?;
        return Ok(Some((archive, 0)));
    }
    after_program(file, read, options, (limits, cancel), (progress, progress))
}

/// The first archive rars opens after a program, within the first 8 MiB
/// rars searches. Each place that holds a RAR 1.5 or RAR 5 signature is
/// tried in turn, since a program may hold those bytes as a constant; their
/// headers carry checksums, so a constant does not pass for an archive.
/// RAR 1.3 headers carry none, so a RAR 1.3 signature counts only after a
/// program that RAR 1.4 marked as its self-extractor, with "RSFX" at offset
/// 28 (see `tests/fixtures/LICENSES.md` in rars, which keeps such an
/// archive, `rar13/SFXSRC.EXE`).
///
/// A RAR 4 main header is short and its checksum only 16 bits, so a program
/// may hold one by chance or as a template. After a program, an archive
/// counts only if it holds a member or reaches its end; an empty one that
/// breaks off is not taken for the archive. `None` when nothing counts.
///
/// `scanning` receives Detecting for the search, when it reads more than
/// 1 MiB, and `progress` Reading for each candidate's headers.
fn after_program(
    file: &SharedFile,
    read: &Arc<AtomicU64>,
    options: ArchiveReadOptions<'_>,
    (limits, cancel): (&ArchiveLimits, &CancellationToken),
    (scanning, progress): (&OpenProgressSink, &OpenProgressSink),
) -> Result<Option<(Archive, u64)>, ArchiveError> {
    let length = file.handle().metadata()?.len();
    let scan_length = length.min(rars::SFX_SCAN_LIMIT as u64 + SIGNATURE_RAR5.len() as u64);
    if scan_length > limits.max_read_bytes {
        return Err(ArchiveError::LimitExceeded(format!(
            "the search for a RAR archive after a program reads {scan_length} bytes"
        )));
    }
    let mut scan = Vec::with_capacity(
        usize::try_from(scan_length)
            .map_err(|_| ArchiveError::LimitExceeded("RAR signature search".into()))?,
    );
    let mut reader = file.handle().try_clone()?;
    reader.rewind()?;
    let mut reader = reader.take(scan_length);
    let detecting = |scanned| OpenProgress::bytes(OpenPhase::Detecting, scanned, Some(scan_length));
    let reported = scan_length > SCAN_REPORTED;
    if reported {
        scanning.report(detecting(0));
    }
    loop {
        cancel.check()?;
        let count = (&mut reader).take(SCAN_CHUNK).read_to_end(&mut scan)?;
        read.fetch_add(count as u64, Ordering::Relaxed);
        if count == 0 {
            break;
        }
        if reported {
            scanning.report(detecting(scan.len() as u64));
        }
    }
    if reported {
        // The candidates come next, each with reports of its own.
        scanning.finish(detecting(scan.len() as u64));
    }
    let mut from = 0;
    for _ in 0..PROGRAM_CANDIDATES {
        cancel.check()?;
        let Some(found) =
            rars::find_archive_start(&scan[from..], rars::SFX_SCAN_LIMIT.saturating_sub(from))
        else {
            break;
        };
        let start = from + found.offset;
        let weak = found.family == ArchiveFamily::Rar13;
        if weak && scan.get(28..32) != Some(&b"RSFX"[..]) {
            break;
        }
        match parse_at(file, start as u64, read, options, progress) {
            // A RAR 1.3 candidate that leads rars to a later signature is
            // not the archive it was tried as.
            Ok(archive)
                if archive.sfx_offset() == 0
                    && (archive.members().next().is_some() || archive.truncation().is_none()) =>
            {
                return Ok(Some((archive, start as u64)));
            }
            Ok(_) => {}
            Err(error)
                if is_password_error(&error)
                    || matches!(
                        error.kind(),
                        ErrorKind::Cancelled | ErrorKind::ResourceLimit
                    ) =>
            {
                return Err(map_header_error(&file.handle(), start as u64, &error, read));
            }
            Err(_) => {}
        }
        if weak {
            break;
        }
        from = start + 1;
    }
    Ok(None)
}

fn no_archive_after_program() -> ArchiveError {
    ArchiveError::Unsupported(format!(
        "no RAR archive follows the program in its first {}",
        size_text(rars::SFX_SCAN_LIMIT as u64)
    ))
}

impl RarProvider {
    /// Open the archive in `source`. `start` says where it begins when the
    /// caller knows, as a save does that wrote it after a program, or as
    /// detection found it; without it the archive is looked for.
    pub(super) fn open_at(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        start: Option<u64>,
        password: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        let progress = OpenProgressSink::default();
        self.open_found(
            source,
            policy,
            (limits, cancel),
            start,
            password,
            &progress,
            None,
        )?
        .ok_or_else(no_archive_after_program)
    }

    /// As [`Self::open_at`], with `None` when the file does not start with
    /// an archive and none follows a program. Every other failure is the
    /// archive's own and is reported as it is. A volume of a set opens the
    /// set through `sidecars`; without them it is refused.
    #[allow(clippy::too_many_arguments)]
    fn open_found(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        (limits, cancel): (&ArchiveLimits, &CancellationToken),
        start: Option<u64>,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
        sidecars: Option<&SidecarAccess>,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        let ProviderSource { path, file, meter } = source;
        let stamp = Stamp::of(&file)?;
        let token = ReadCancellation::from_flag(cancel.shared_flag());
        // Every parse of this open, each volume of a set included, derives
        // a password's key through one cache, which the archive keeps; the
        // open reports each derivation and stops it on Cancel.
        let key_watch = KeyWatch::default();
        let keys = key_watch.cache();
        let _watching = key_watch.watch(progress, cancel);
        let mut options = ArchiveReadOptions::new()
            .with_cancellation(&token)
            .with_keys(&keys)
            .with_max_header_count(limits.max_entries.saturating_add(16))
            .with_max_header_bytes(limits.max_metadata_bytes);
        options.password = password.map(ArchivePassword::expose);
        let identity = Handle::from_file(file.try_clone()?)?;
        let file = SharedFile::new(file);
        // Every header read adds to the source's meter as it is made.
        let read = meter.counter();
        let (archive, start) = match start {
            Some(start) => {
                let archive = parse_at(&file, start, &read, options, progress)
                    .map_err(|error| map_header_error(&file.handle(), start, &error, &read))?;
                if start != 0 && archive.sfx_offset() != 0 {
                    return Err(ArchiveError::InvalidArchive(
                        "the RAR archive does not start where it was written".into(),
                    ));
                }
                (archive, start)
            }
            None => match locate(&file, &read, options, (limits, cancel), progress)? {
                Some(found) => found,
                None => return Ok(None),
            },
        };
        cancel.check()?;
        let (archive, start, set) = if archive.is_volume() {
            let Some(access) = sidecars else {
                // A set opens only from its own files, where its other
                // volumes are found beside the one selected.
                return Err(ArchiveError::UnsupportedLayout(
                    UnsupportedLayout::EnclosedRarVolume,
                ));
            };
            // The set keeps the selected volume as it was parsed here and
            // parses every other volume through readers of its own.
            let set = volumes::open_set(volumes::SetRequest {
                path: &path,
                file: file.handle().try_clone()?,
                start,
                selected: Some(archive),
                access,
                options,
                limits,
                cancel,
                read: &read,
                progress,
            })?;
            (
                set.archives[0].clone(),
                set.first_start(),
                Some(Arc::new(set)),
            )
        } else {
            (archive, start, None)
        };
        let members: Vec<ArchiveMember> = match &set {
            Some(set) => set.members()?,
            None => archive.members().collect(),
        };
        if members.len() as u64 > limits.max_entries {
            return Err(ArchiveError::LimitExceeded("archive entry count".into()));
        }
        // Each step from here on goes through every entry. With a million of
        // them all steps together take seconds (#1152).
        cancel.check()?;
        let detected = match &set {
            Some(set) => set.legacy_name_encoding(),
            None => archive.detect_legacy_name_encoding(),
        }
        .and_then(filename_encoding);
        let mut warnings = Vec::new();
        let mut comment_read = CommentRead::Read;
        let comment_limit = limits.max_metadata_bytes.min(COMMENT_MEMORY);
        let comment = match read_comment(&archive, options.password, &token, comment_limit) {
            Ok(comment) => comment,
            // An encrypted comment needs the password; the archive still
            // opens. A wrong password shows when an entry is read.
            Err(error) if is_password_error(&error) => {
                comment_read = CommentRead::Encrypted;
                warnings.push(
                    "The archive comment is encrypted; it shows when the archive is opened with its password."
                        .into(),
                );
                None
            }
            Err(error) if error.kind() == ErrorKind::Cancelled => {
                return Err(ArchiveError::Cancelled);
            }
            // The comment is not part of any file: one that is damaged, or
            // larger than a background read's metadata budget or than a
            // comment held in memory, leaves the files readable, but a save
            // could not keep it.
            Err(error) if error.kind() == ErrorKind::ResourceLimit => {
                comment_read = CommentRead::Unreadable;
                warnings.push(match error.root_cause() {
                    rars::Error::Rar50DictionaryLimitExceeded { limit, required } => format!(
                        "The archive comment declares a {} dictionary, more than the {} RAR 7 allows, and is not shown.",
                        size_text(*required),
                        size_text(*limit)
                    ),
                    _ => format!(
                        "The archive comment is larger than {} and is not shown.",
                        size_text(comment_limit)
                    ),
                });
                None
            }
            Err(error) => {
                comment_read = CommentRead::Unreadable;
                warnings.push(format!("The archive comment cannot be read: {error}."));
                None
            }
        };
        cancel.check()?;
        let facts = ArchiveFacts::of(&archive, &members, comment_read);
        cancel.check()?;
        let (sources, data) = resolve_references(&members);
        cancel.check()?;
        let solid_before = largest_before(&members, archive.is_solid());
        let window_needs = window_needs(&members, archive.is_solid());
        let entries = build_entries(&members, &sources, policy, detected, cancel, progress)?;
        let compressed_size = members.iter().map(|member| member.meta.packed_size).sum();
        let uncompressed_size = members
            .iter()
            .filter(|member| !member.meta.is_directory)
            .map(|member| member.meta.unpacked_size)
            .fold(0u64, u64::saturating_add);
        if archive.truncation().is_some() {
            warnings.push(
                "The archive ends before its last header; the entries after it are missing.".into(),
            );
        }
        if !archive.header_damage().is_empty() {
            warnings.push(format!(
                "{} damaged header(s) were skipped.",
                archive.header_damage().len()
            ));
        }
        cancel.check()?;
        let edit_blocker = match &set {
            Some(_) => Some("it is a volume set, which ArcForge reads but does not edit".into()),
            None => rewrite::editing_blocker(&archive, &members, &facts, comment_read),
        };
        let mut disabled = Vec::new();
        if let Some(reason) = &edit_blocker {
            warnings.push(format!("Editing is turned off: {reason}."));
            disabled.push(ArchiveCapability::SaveCopy);
        }
        // Repairing needs a recovery record, rebuilding a volume set.
        if !facts.recovery_record && !facts.volume && set.is_none() {
            disabled.push(ArchiveCapability::Repair);
        }
        let legacy_separator = b"\\/".iter().copied().find(|separator| {
            members
                .iter()
                .any(|member| member.meta.name_bytes().contains(separator))
        });
        cancel.check()?;
        let revision = metadata_revision(&stamp, start, &members, comment.as_deref());
        cancel.check()?;
        let revision = match &set {
            Some(set) => volume_set_revision(&revision, set),
            None => revision,
        };
        // Encrypted headers were read with the password, and rars checked
        // each encrypted file's check value as it parsed them.
        let checked = facts.headers_encrypted
            && members.iter().enumerate().any(|(index, member)| {
                let (archive, at) = match &set {
                    Some(set) => set.first_part(index).unwrap_or((&archive, index)),
                    None => (&archive, index),
                };
                has_check_value(archive, at, member)
            });
        let needs_password = facts.needs_password();
        let headers_encrypted = facts.headers_encrypted;
        let session = RarSession {
            path,
            file,
            stamp,
            start,
            archive,
            members,
            sources,
            data,
            solid_before,
            window_needs,
            detected,
            comment,
            facts,
            opened_read: read.load(Ordering::Relaxed),
            read,
            identity,
            revision: revision.clone(),
            edit_blocker,
            legacy_separator,
            password: Mutex::new(None),
            volumes: set,
            keys: Arc::clone(&keys),
            key_watch: key_watch.clone(),
        };
        if let Some(password) = password {
            if headers_encrypted {
                session.keep_password(password, checked);
            } else if needs_password {
                // The headers were read without it: check it as Enter
                // Password would, so a wrong one is refused here.
                session.unlock(password, None, cancel)?;
            }
        }
        Ok(Some(OpenedArchive {
            format: RAR_FORMAT.into(),
            metadata_revision: revision,
            contents: ArchiveContents {
                entries,
                compressed_size,
                uncompressed_size,
                comment_hex: session.comment.as_deref().map(hex).unwrap_or_default(),
                warnings,
            },
            disabled,
            session: Arc::new(session),
        }))
    }
}

/// The archive comment, at most `max_bytes` of it, without the NUL that
/// RAR's own comment editor ends the text with: it is not part of what the
/// user wrote. Its window never holds more than `max_bytes`, which is at
/// most [`COMMENT_MEMORY`], so only a dictionary past RAR 7's is refused.
pub(super) fn read_comment(
    archive: &Archive,
    password: Option<&[u8]>,
    token: &ReadCancellation,
    max_bytes: u64,
) -> rars::Result<Option<Vec<u8>>> {
    let mut options = ArchiveReadOptions::new()
        .with_cancellation(token)
        .with_max_member_output_bytes(max_bytes)
        .with_max_rar50_dictionary_bytes(DICTIONARY_MAX);
    options.password = password;
    Ok(archive.comment_with_options(options)?.map(|mut comment| {
        while comment.last() == Some(&0) {
            comment.pop();
        }
        comment
    }))
}

/// Facts about the whole archive that Info shows.
#[derive(Clone, Debug, Default)]
struct ArchiveFacts {
    version: &'static str,
    solid: bool,
    locked: bool,
    recovery_record: bool,
    /// The main header says the archive is a volume of a set.
    volume: bool,
    headers_encrypted: bool,
    encrypted_members: usize,
    /// The comment's data is encrypted, or could not be read without the
    /// password.
    comment_encrypted: bool,
}

impl ArchiveFacts {
    fn of(archive: &Archive, members: &[ArchiveMember], comment: CommentRead) -> Self {
        let mut facts = Self {
            encrypted_members: members
                .iter()
                .filter(|member| member.meta.is_encrypted)
                .count(),
            comment_encrypted: comment == CommentRead::Encrypted
                || rewrite::comment_data_encrypted(archive),
            volume: archive.is_volume(),
            ..Self::default()
        };
        match archive {
            Archive::Rar13(_) => {
                facts.version = "RAR 1.3";
                facts.solid = members.iter().any(ArchiveMember::is_solid);
            }
            Archive::Rar15To40(inner) => {
                facts.version = "RAR 1.5 to 4";
                facts.solid = inner.main.is_solid();
                facts.locked = inner.main.flags & 0x0004 != 0;
                facts.recovery_record = inner.main.has_recovery_record();
                facts.headers_encrypted = inner.main.flags & 0x0080 != 0;
            }
            Archive::Rar50Plus(inner) => {
                facts.version = if members.iter().any(|member| codec_id(member) == "rar7") {
                    "RAR 7"
                } else {
                    "RAR 5"
                };
                facts.solid = inner.main.is_solid();
                facts.locked = inner.main.is_locked();
                facts.recovery_record = inner.main.has_recovery_record();
                facts.headers_encrypted = inner.main.encrypted_headers;
            }
            _ => facts.version = "RAR",
        }
        facts
    }

    /// Whether anything in the archive needs a password to be read.
    fn needs_password(&self) -> bool {
        self.headers_encrypted || self.encrypted_members > 0 || self.comment_encrypted
    }
}

/// The RAR 5 file header of member `index`, when it is one.
fn rar5_file<'a>(
    archive: &'a Archive,
    index: usize,
    member: &ArchiveMember,
) -> Option<&'a rars::rar50::FileHeader> {
    let Archive::Rar50Plus(inner) = archive else {
        return None;
    };
    inner
        .files()
        .nth(index)
        .filter(|file| file.name == member.meta.name)
}

/// Whether member `index` is a RAR 5 file whose encryption record carries a
/// password check value. WinRAR 5.21 and earlier wrote an all-zero value,
/// which proves nothing and does not count.
fn has_check_value(archive: &Archive, index: usize, member: &ArchiveMember) -> bool {
    member.meta.is_encrypted
        && rar5_file(archive, index, member).is_some_and(|file| {
            file.encryption
                .as_ref()
                .and_then(|encryption| encryption.check_value)
                .is_some_and(|value| value[..8] != [0; 8])
        })
}

/// The cipher a member is encrypted with, from the version that packed it.
fn cipher_name(member: &ArchiveMember) -> &'static str {
    match &member.detail {
        ArchiveMemberDetail::Rar50Plus { .. } => "AES-256",
        ArchiveMemberDetail::Rar15To40 { unpack_version, .. } => match unpack_version {
            0..=14 => "RAR 1.3 cipher",
            15..=19 => "RAR 1.5 cipher",
            20..=28 => "RAR 2.0 cipher",
            _ => "AES-128",
        },
        _ => "RAR 1.3 cipher",
    }
}

/// Whether a RAR 5 archive's encryption header, at `start` in `file`,
/// carries a password check value. RAR 5.21 and later write one; without it
/// a wrong password shows only as a header checksum failure. `None` when
/// the bytes there are not a RAR 5 archive encryption header.
fn rar5_header_check_value(file: &File, start: u64, read: &AtomicU64) -> Option<bool> {
    fn vint(bytes: &[u8], at: &mut usize) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *bytes.get(*at)?;
            *at += 1;
            value |= u64::from(byte & 0x7f).checked_shl(shift)?;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
    let mut head = [0u8; 64];
    let mut reader = file.try_clone().ok()?;
    reader.seek(SeekFrom::Start(start)).ok()?;
    let count = reader.read(&mut head).ok()?;
    read.fetch_add(count as u64, Ordering::Relaxed);
    let head = &head[..count];
    if !head.starts_with(SIGNATURE_RAR5) {
        return None;
    }
    // CRC32, header size, header type 4, header flags, then the
    // encryption version and its flags, whose bit 0 is the check value.
    let mut at = SIGNATURE_RAR5.len() + 4;
    let _size = vint(head, &mut at)?;
    if vint(head, &mut at)? != 4 {
        return None;
    }
    let flags = vint(head, &mut at)?;
    if flags & 1 != 0 {
        vint(head, &mut at)?;
    }
    if flags & 2 != 0 {
        vint(head, &mut at)?;
    }
    let _version = vint(head, &mut at)?;
    Some(vint(head, &mut at)? & 1 != 0)
}

/// The ArcForge error for a failure to read the headers at `start`: a
/// wrong password says whether RAR 5's check value refused it, or only the
/// decrypted headers' checksum did, which damage would also cause.
/// Only diagnostic metadata is returned, never password bytes. Reading
/// the check value adds to `read`.
fn map_header_error(
    file: &File,
    start: u64,
    error: &rars::Error,
    read: &AtomicU64,
) -> ArchiveError {
    match map_error(error, None) {
        ArchiveError::WrongPassword { entry_id, .. } => ArchiveError::WrongPassword {
            entry_id,
            evidence: if rar5_header_check_value(file, start, read) == Some(true) {
                PasswordEvidence::CheckValue
            } else {
                PasswordEvidence::Checksum
            },
        },
        other => other,
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn utc_text(seconds: i64) -> Option<String> {
    let time = jiff::Timestamp::from_second(seconds).ok()?;
    Some(time.strftime("%Y-%m-%d %H:%M:%S").to_string())
}

/// The ArcForge encoding for an encoding rars detected. Code pages that
/// ArcForge does not decode leave the names in CP437, provisionally.
fn filename_encoding(encoding: LegacyNameEncoding) -> Option<FilenameEncoding> {
    Some(match encoding {
        LegacyNameEncoding::Cp437 => FilenameEncoding::Cp437,
        LegacyNameEncoding::Cp850 => FilenameEncoding::Cp850,
        LegacyNameEncoding::Cp852 => FilenameEncoding::Cp852,
        LegacyNameEncoding::Cp866 => FilenameEncoding::Cp866,
        LegacyNameEncoding::Windows1251 => FilenameEncoding::Windows1251,
        LegacyNameEncoding::Windows1252 => FilenameEncoding::Windows1252,
        LegacyNameEncoding::Utf8 => FilenameEncoding::Utf8,
        LegacyNameEncoding::Cp932 => FilenameEncoding::ShiftJis,
        LegacyNameEncoding::Cp936 => FilenameEncoding::Gbk,
        LegacyNameEncoding::Cp949 => FilenameEncoding::EucKr,
        LegacyNameEncoding::Cp950 => FilenameEncoding::Big5,
        _ => return None,
    })
}

/// The codec ID of a member's compression generation, from its header.
fn codec_id(member: &ArchiveMember) -> &'static str {
    if member.meta.is_stored && !member.meta.is_directory {
        return "stored";
    }
    match &member.detail {
        ArchiveMemberDetail::Rar13 { .. } => "rar13",
        ArchiveMemberDetail::Rar15To40 { unpack_version, .. } => match unpack_version {
            0..=15 => "rar15",
            16..=26 => "rar20",
            _ => "rar29",
        },
        ArchiveMemberDetail::Rar50Plus {
            compression_info, ..
        } => {
            if compression_info & 0x3f == 0 {
                "rar5"
            } else {
                "rar7"
            }
        }
        _ => "rar5",
    }
}

/// The compression method a member was packed with, 0 (store) to 5 (best).
fn method_level(member: &ArchiveMember) -> Option<u8> {
    match &member.detail {
        ArchiveMemberDetail::Rar15To40 { method, .. } => method.checked_sub(0x30),
        ArchiveMemberDetail::Rar50Plus {
            compression_info, ..
        } => u8::try_from((compression_info >> 7) & 7).ok(),
        _ => None,
    }
}

/// The dictionary a RAR 5 or 7 member needs, in bytes.
fn dictionary_bytes(member: &ArchiveMember) -> Option<u64> {
    let ArchiveMemberDetail::Rar50Plus {
        compression_info, ..
    } = &member.detail
    else {
        return None;
    };
    if member.meta.is_directory || member.meta.is_stored {
        return None;
    }
    let power = (compression_info >> 10) & 0x1f;
    let base = 128u64 * 1024;
    let size = base.checked_shl(u32::try_from(power).ok()?)?;
    // RAR 7 adds 1/32 steps of the base size above it.
    let fraction = if compression_info & 0x3f != 0 {
        (compression_info >> 15) & 0x1f
    } else {
        0
    };
    size.checked_add(size / 32 * fraction)
}

/// The solid bit of a RAR 5 file's compression information: the file
/// continues the window of the file before it.
const COMPRESSION_SOLID: u64 = 0x40;

/// What reading each member takes for its RAR 5 or 7 window: the smaller
/// of its dictionary and the data the window can reach, which is the file
/// itself, or in a solid stream every compressed file from the stream's
/// first up to and including it. rars grows the window as decoded bytes
/// arrive, up to the dictionary (`StreamingOutput::make_room` and
/// `ReaderState::remember_history` in its `codec/rar50.rs`), so a 10 MiB
/// file with a 64 GiB dictionary takes about 10 MiB. Stored files do not
/// pass through the window. A read of a solid archive decodes it from its
/// start, and rars keeps a window's allocation for the next stream, so
/// there a member needs the most of any member up to it. RAR 1.5 to 4
/// dictionaries, at most 4 MiB, are not counted.
fn window_needs(members: &[ArchiveMember], solid: bool) -> Vec<u64> {
    let mut reach = 0_u64;
    let mut most = 0_u64;
    members
        .iter()
        .map(|member| {
            let need = match (&member.detail, dictionary_bytes(member)) {
                (
                    ArchiveMemberDetail::Rar50Plus {
                        compression_info, ..
                    },
                    Some(dictionary),
                ) if member.meta.has_payload() => {
                    if compression_info & COMPRESSION_SOLID == 0 {
                        reach = 0;
                    }
                    reach = reach.saturating_add(member.meta.unpacked_size);
                    dictionary.min(reach)
                }
                _ => 0,
            };
            if solid {
                most = most.max(need);
                most
            } else {
                need
            }
        })
        .collect()
}

/// How a member is represented as an entry.
#[derive(Clone, Debug, Eq, PartialEq)]
enum MemberKind {
    File,
    Directory,
    /// A symbolic link or junction. A RAR 5 link keeps its target in its
    /// header; a RAR 2.9 to 4 link keeps it as its data, and `target` is
    /// empty.
    Link {
        target: Vec<u8>,
        header: bool,
        /// Whether the target is a folder, when the header says.
        directory: Option<bool>,
        /// A Windows link or junction, whose target separates its
        /// components with `\`.
        windows: bool,
        junction: bool,
    },
    /// A hard link or a file copy, whose data is another member's.
    Reference {
        target: Vec<u8>,
        hard: bool,
    },
    /// A RAR 5 redirection of a type this provider does not know.
    UnknownLink,
}

fn member_kind(member: &ArchiveMember) -> MemberKind {
    // The redirection comes first: a Windows link to a folder, and a
    // junction, also carry the directory flag.
    if let ArchiveMemberDetail::Rar50Plus {
        redirection: Some(redirection),
        ..
    } = &member.detail
    {
        let target = redirection.target_name.clone();
        let directory = redirection.flags & 1 != 0;
        return match redirection.redirection_type {
            1 | 2 => MemberKind::Link {
                target,
                header: true,
                directory: Some(directory),
                windows: redirection.redirection_type == 2,
                junction: false,
            },
            3 => MemberKind::Link {
                target,
                header: true,
                directory: Some(true),
                windows: true,
                junction: true,
            },
            4 | 5 => MemberKind::Reference {
                target,
                hard: redirection.redirection_type == 4,
            },
            _ => MemberKind::UnknownLink,
        };
    }
    if member.meta.is_directory {
        return MemberKind::Directory;
    }
    // As RAR and rars extract them, only a member made on Unix is a link;
    // a BeOS member with the same mode is an ordinary file.
    if member.is_legacy_unix_symlink() && member.meta.host_os == Some(3) {
        return MemberKind::Link {
            target: Vec::new(),
            header: false,
            directory: None,
            windows: false,
            junction: false,
        };
    }
    MemberKind::File
}

/// Whether a member has data this provider decodes: a file, or a RAR 2.9
/// to 4 link, whose target is its data.
fn has_data(member: &ArchiveMember) -> bool {
    matches!(
        member_kind(member),
        MemberKind::File | MemberKind::Link { header: false, .. }
    )
}

/// For every member, the earlier member a hard link or file copy names,
/// and the member whose data each one reads: itself for a file or a RAR 4
/// link, the named member's for a hard link or copy. A hard link or copy
/// names a member by its stored name, which must come earlier and have the
/// same size, as RAR writes them; one that names no such member reads no
/// data.
fn resolve_references(members: &[ArchiveMember]) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
    let mut sources = vec![None; members.len()];
    let mut data = vec![None; members.len()];
    let mut latest: std::collections::HashMap<&[u8], usize> = std::collections::HashMap::new();
    for (index, member) in members.iter().enumerate() {
        match member_kind(member) {
            MemberKind::File => {
                data[index] = Some(index);
                latest.insert(&member.meta.name, index);
            }
            MemberKind::Link { header: false, .. } => data[index] = Some(index),
            MemberKind::Reference { target, .. } => {
                let source = latest.get(target.as_slice()).copied().filter(|&source| {
                    members[source].meta.unpacked_size == member.meta.unpacked_size
                });
                if let Some(source) = source {
                    sources[index] = Some(source);
                    data[index] = data[source];
                    // A later hard link or copy may name this one.
                    latest.insert(&member.meta.name, index);
                }
            }
            _ => {}
        }
    }
    (sources, data)
}

/// The entry kind and link of a member, or a warning when the member is a
/// link ArcForge cannot write, which then becomes a special entry.
fn entry_kind(
    kind: &MemberKind,
    source: Option<usize>,
) -> (EntryKind, Option<EntryLink>, Option<String>) {
    match kind {
        MemberKind::File => (EntryKind::File, None, None),
        MemberKind::Directory => (EntryKind::Directory, None, None),
        MemberKind::Link {
            header: false,
            directory,
            junction,
            ..
        } => (
            EntryKind::Symlink,
            Some(EntryLink::Symbolic {
                target: None,
                directory: *directory,
                junction: *junction,
            }),
            None,
        ),
        MemberKind::Link {
            target,
            directory,
            windows,
            junction,
            ..
        } => match std::str::from_utf8(target) {
            Ok(text) => {
                // A Windows target separates its components with `\`;
                // extraction reads `/` on every system.
                let text = if *windows {
                    text.replace('\\', "/")
                } else {
                    text.to_owned()
                };
                (
                    EntryKind::Symlink,
                    Some(EntryLink::Symbolic {
                        target: Some(text),
                        directory: *directory,
                        junction: *junction,
                    }),
                    Some(format!("Link to {}.", String::from_utf8_lossy(target))),
                )
            }
            Err(_) => (
                EntryKind::Special,
                None,
                Some("A link whose target is not UTF-8 text, as RAR 5 requires.".to_owned()),
            ),
        },
        MemberKind::Reference { target, hard } => {
            let what = if *hard { "Hard link to" } else { "Copy of" };
            let target = String::from_utf8_lossy(target);
            match source {
                Some(source) => {
                    let source = source as EntryId;
                    let link = if *hard {
                        EntryLink::HardLink { source }
                    } else {
                        EntryLink::Copy { source }
                    };
                    (
                        EntryKind::File,
                        Some(link),
                        Some(format!("{what} {target}.")),
                    )
                }
                None => (
                    EntryKind::Special,
                    None,
                    Some(format!(
                        "{what} {target}, which is not an earlier file of the same size in the archive."
                    )),
                ),
            }
        }
        MemberKind::UnknownLink => (
            EntryKind::Special,
            None,
            Some("A link of a type ArcForge does not know.".to_owned()),
        ),
    }
}

/// Decode a member's name under the policy. RAR 5 names, and RAR 1.5 to 4
/// names with a Unicode field, are Unicode by format. Legacy names decode
/// with the chosen encoding, else with the detected one, provisionally.
fn resolve_name(
    member: &ArchiveMember,
    choice: FilenameChoice,
    detected: Option<FilenameEncoding>,
) -> NameResolution {
    let raw = member.meta.name_bytes();
    let legacy = member.meta.family != ArchiveFamily::Rar50Plus;
    let finish = |display: String, encoding, provenance, state, diagnostics: Vec<String>| {
        let display = if legacy {
            display.replace('\\', "/")
        } else {
            display
        };
        NameResolution {
            display,
            encoding,
            provenance,
            state,
            diagnostics,
            candidates: Vec::new(),
            selected_candidate: None,
        }
    };
    if member.name_is_unicode() {
        let mut diagnostics = Vec::new();
        if choice.encoding.is_some() || choice.recovery {
            diagnostics.push(
                "The archive stores this name in Unicode, so a fallback encoding does not apply."
                    .to_owned(),
            );
        }
        return match std::str::from_utf8(raw) {
            Ok(text) => finish(
                text.to_owned(),
                Some(FilenameEncoding::Utf8),
                if legacy {
                    NameProvenance::UnicodePath
                } else {
                    NameProvenance::DeclaredUtf8
                },
                NameState::Resolved,
                diagnostics,
            ),
            Err(_) => escaped(raw, Some(FilenameEncoding::Utf8)),
        };
    }
    if raw.is_ascii() {
        return finish(
            String::from_utf8_lossy(raw).into_owned(),
            None,
            NameProvenance::Ascii,
            NameState::Resolved,
            Vec::new(),
        );
    }
    // The archive's own guess is for the names that are not UTF-8 for sure.
    let origin = super::names::NameOrigin {
        code_page_system: matches!(member.meta.host_os, None | Some(0..=2)),
        other_encoding: true,
    };
    if choice.encoding.is_none()
        && let Some((text, state)) = super::names::utf8_by_bytes(raw, origin)
    {
        return finish(
            text.to_owned(),
            Some(FilenameEncoding::Utf8),
            NameProvenance::UndeclaredUtf8,
            state,
            Vec::new(),
        );
    }
    let (encoding, provenance, state) = match choice.encoding {
        Some(encoding) => (encoding, NameProvenance::UserFallback, NameState::Resolved),
        None => match detected {
            Some(encoding) => (
                encoding,
                NameProvenance::DetectedEncoding,
                NameState::Provisional,
            ),
            None => (
                FilenameEncoding::Cp437,
                NameProvenance::ProvisionalCp437,
                NameState::Provisional,
            ),
        },
    };
    match super::names::decode(raw, encoding) {
        Some(text) => finish(text, Some(encoding), provenance, state, Vec::new()),
        None => escaped(raw, Some(encoding)),
    }
}

fn escaped(raw: &[u8], encoding: Option<FilenameEncoding>) -> NameResolution {
    let mut display = String::new();
    for byte in raw {
        let _ = write!(display, "\\x{byte:02x}");
    }
    NameResolution {
        display,
        encoding,
        provenance: NameProvenance::EscapedBytes,
        state: NameState::Invalid,
        diagnostics: vec![
            "The stored name cannot be decoded with the selected encoding.".to_owned(),
        ],
        candidates: Vec::new(),
        selected_candidate: None,
    }
}

fn modified_time(member: &ArchiveMember) -> (ModifiedTime, Option<String>) {
    let stored = member.meta.stored_modification_time();
    match member.meta.family {
        ArchiveFamily::Rar50Plus => {
            let seconds = member
                .meta
                .modification_time()
                .map(|time| time.unix_seconds());
            (
                ModifiedTime {
                    utc_seconds: seconds,
                    dos_seconds: None,
                },
                seconds.and_then(utc_text),
            )
        }
        _ => {
            let Some((year, month, day, hour, minute, second)) =
                stored.and_then(rars::StoredTimestamp::calendar_fields)
            else {
                return (ModifiedTime::default(), None);
            };
            let seconds = super::provider::civil_seconds(year, month, day, hour, minute, second);
            let text = seconds.map(|_| {
                format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
            });
            (
                ModifiedTime {
                    utc_seconds: None,
                    dos_seconds: seconds,
                },
                text,
            )
        }
    }
}

fn member_crc32(member: &ArchiveMember) -> Option<u32> {
    match &member.detail {
        ArchiveMemberDetail::Rar15To40 { crc32, .. } => Some(*crc32),
        ArchiveMemberDetail::Rar50Plus { crc32, .. } => *crc32,
        _ => None,
    }
}

/// rars checks the data it decodes against the member's checksum: the
/// 16-bit checksum of RAR 1.3, the CRC32 of RAR 1.5 to 4, and the CRC32 or
/// BLAKE2sp hash of RAR 5, where both are optional.
pub(super) fn data_is_checked(member: &ArchiveMember) -> bool {
    match &member.detail {
        ArchiveMemberDetail::Rar50Plus { crc32, hash, .. } => {
            crc32.is_some() || matches!(hash, Some(ArchiveMemberHash::Blake2sp(_)))
        }
        _ => true,
    }
}

/// The error for a member of a solid archive that comes after a damaged one
/// and whose data is not checked ([`data_is_checked`]): nothing says that it
/// is right.
fn after_damage(entry: EntryId) -> ArchiveError {
    ArchiveError::InvalidArchive(format!(
        "entry {entry} comes after damaged data in a solid archive, and it has no checksum of its own"
    ))
}

fn member_checksums(member: &ArchiveMember) -> Vec<EntryChecksum> {
    let mut checksums: Vec<EntryChecksum> = member_crc32(member)
        .filter(|_| !member.meta.is_directory)
        .map(EntryChecksum::crc32)
        .into_iter()
        .collect();
    if let ArchiveMemberDetail::Rar50Plus {
        hash: Some(ArchiveMemberHash::Blake2sp(hash)),
        ..
    } = &member.detail
    {
        checksums.push(EntryChecksum::blake2sp(hash));
    }
    checksums
}

/// POSIX permission bits from a member made on Unix.
fn unix_mode(member: &ArchiveMember) -> Option<u32> {
    (member.meta.attr_source() == rars::AttrSource::Unix)
        .then(|| u32::try_from(member.meta.file_attr).ok())
        .flatten()
}

fn build_entries(
    members: &[ArchiveMember],
    sources: &[Option<usize>],
    policy: &FilenamePolicy,
    detected: Option<FilenameEncoding>,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let mut entries = Vec::with_capacity(members.len());
    let total = Some(members.len() as u64);
    for (index, member) in members.iter().enumerate() {
        if index % 1024 == 0 {
            cancel.check()?;
            progress.report(OpenProgress::entries(
                OpenPhase::Listing,
                index as u64,
                total,
            ));
        }
        let id = index as EntryId;
        let kind = member_kind(member);
        let name = resolve_name(member, policy.choice_for(id), detected);
        let (modified_time, modified) = modified_time(member);
        let mode = unix_mode(member);
        let mut warnings = Vec::new();
        if member.meta.is_encrypted {
            warnings.push(format!(
                "Encrypted with {}; reading it needs the archive's password.",
                cipher_name(member)
            ));
        }
        if member.meta.is_split_before || member.meta.is_split_after {
            warnings.push("Continues in another volume of a volume set (#84).".to_owned());
        }
        let (entry_kind, link, note) = entry_kind(&kind, sources.get(index).copied().flatten());
        warnings.extend(note);
        // A folder records 0, as in ZIP, so archive totals stay known.
        let size = Some(member.meta.unpacked_size);
        entries.push(ArchiveEntry {
            id,
            name,
            raw_name_hex: hex(member.meta.name_bytes()),
            raw_extra_hex: String::new(),
            raw_comment_hex: String::new(),
            flags: 0,
            raw_local_name_hex: hex(member.meta.name_bytes()),
            raw_local_extra_hex: String::new(),
            local_flags: 0,
            compressed_size: member.meta.packed_size,
            size: member.meta.unpacked_size,
            compression_method: 0,
            crc32: member_crc32(member).unwrap_or(0),
            kind: entry_kind,
            unix_mode: mode.filter(|&mode| mode >> 16 == 0 && mode != 0),
            posix_permissions: mode.map(|mode| mode & 0o7777),
            // A Windows link to a folder carries the directory flag, but it
            // is a link, not a folder of the tree.
            is_directory: entry_kind == EntryKind::Directory,
            encrypted: member.meta.is_encrypted,
            local_header_offset: 0,
            modified,
            modified_time,
            warnings,
            container: EntryFacts {
                size,
                packed_size: Some(member.meta.packed_size),
                checksums: member_checksums(member),
                codec: (!member.meta.is_directory).then(|| codec_id(member).to_owned()),
            },
            link,
        });
    }
    progress.finish(OpenProgress::entries(
        OpenPhase::Listing,
        entries.len() as u64,
        total,
    ));
    Ok(entries)
}

/// SHA-256 over the source's size and time, where the archive starts after
/// a program, and every member's header fields, so the same archive gives
/// the same revision.
fn metadata_revision(
    stamp: &Stamp,
    start: u64,
    members: &[ArchiveMember],
    comment: Option<&[u8]>,
) -> String {
    let mut revision = Sha256::new();
    revision.update(b"rar");
    revision.update(stamp.length.to_le_bytes());
    if start != 0 {
        revision.update(b"sfx");
        revision.update(start.to_le_bytes());
    }
    if let Some(modified) = stamp
        .modified
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
    {
        revision.update(modified.as_nanos().to_le_bytes());
    }
    for member in members {
        let meta = &member.meta;
        revision.update((meta.name.len() as u64).to_le_bytes());
        revision.update(&meta.name);
        revision.update(meta.packed_size.to_le_bytes());
        revision.update(meta.unpacked_size.to_le_bytes());
        revision.update(meta.file_attr.to_le_bytes());
        revision.update(member_crc32(member).unwrap_or(0).to_le_bytes());
        revision.update(format!("{:?}", meta.stored_modification_time()).as_bytes());
        revision.update([
            u8::from(meta.is_directory),
            u8::from(meta.is_encrypted),
            u8::from(meta.is_redirection),
        ]);
    }
    if let Some(comment) = comment {
        revision.update(comment);
    }
    hex(&revision.finalize())
}

/// A volume set's revision: the members' revision, bound to every
/// volume's name, length and time, so a changed or replaced volume gives
/// another revision.
fn volume_set_revision(members: &str, set: &volumes::VolumeSet) -> String {
    let mut revision = Sha256::new();
    revision.update(b"rar-volume-set\0");
    revision.update(members.as_bytes());
    for volume in &set.volumes {
        revision.update(b"\0");
        revision.update(volume.name.as_bytes());
        revision.update(volume.length.to_le_bytes());
        revision.update(volume.start.to_le_bytes());
        if let Ok(modified) = std::fs::metadata(volume.file.path())
            .and_then(|metadata| metadata.modified())
            .map(|time| {
                time.duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
            })
        {
            revision.update(modified.as_nanos().to_le_bytes());
        }
    }
    hex(&revision.finalize())
}

/// Whether a decoder may take `needed` bytes for a RAR 5 or 7 window.
pub(super) fn check_window(needed: u64, memory: DecoderMemory) -> Result<(), ArchiveError> {
    memory.check_asking_past(needed, UNASKED_WINDOW)
}

fn is_password_error(error: &rars::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::PasswordRequired | ErrorKind::BadPassword
    )
}

/// The largest dictionary RAR 7 writes and reads: 64 GiB, `UNPACK_MAX_DICT`
/// in UnRAR 7's `rardefs.hpp`, which reads a file with a larger one as an
/// unknown version. rars has no bound of its own and is given this one;
/// a larger dictionary is refused for its entry before decoding.
pub(super) const DICTIONARY_MAX: u64 = 64 << 30;

/// The most a RAR 5 or 7 window takes before the user agrees. RAR 7
/// "refuses to unpack archives with dictionary exceeding 4 GB" unless `-md`
/// or `-mdx` allows it (rar.txt; `WinSizeLimit` in UnRAR's `options.cpp`),
/// to prevent an unexpected large allocation. UnRAR allocates the declared
/// dictionary; rars allocates what the data needs ([`window_needs`]), so
/// ArcForge asks by that need: the desktop asks once, and the command line
/// takes `--max-memory-bytes`.
pub(super) const UNASKED_WINDOW: u64 = 4 << 30;

/// The most of an archive comment, and of all file comments together, held
/// in memory. rars decodes a comment into one buffer and its writer takes it
/// back as one, so a comment cannot be streamed, and a header of a few bytes
/// could otherwise have an open decode gigabytes into memory; a save
/// decodes every file comment at once. This is a bound on that memory, as
/// the 7z header an open the user starts may use the same 128 MiB, not a
/// format limit: RAR itself writes at most 256 KB, other writers more.
pub(super) const COMMENT_MEMORY: u64 = 128 << 20;

/// Why an entry whose dictionary is larger than RAR 7's is not read.
fn dictionary_past_max(dictionary: u64) -> ArchiveError {
    ArchiveError::Unsupported(format!(
        "the entry declares a {} dictionary, more than the {} RAR 7 allows",
        size_text(dictionary),
        size_text(DICTIONARY_MAX)
    ))
}

/// What a RAR 5 archive compresses with at `level`; see
/// [`levels::rar5_settings`].
fn rar5_settings(level: u8) -> Result<Option<rars::Rar50Settings>, ArchiveError> {
    levels::rar5_settings(level).map_err(|error| map_error(&error, None))
}

/// The ArcForge error for a rars error, for `entry` when it belongs to one.
pub(super) fn map_error(error: &rars::Error, entry: Option<EntryId>) -> ArchiveError {
    let message = error.to_string();
    if let rars::Error::Rar50DictionaryLimitExceeded { required, .. } = error.root_cause() {
        return dictionary_past_max(*required);
    }
    match error.kind() {
        ErrorKind::PasswordRequired => ArchiveError::PasswordRequired { entry_id: entry },
        // rars reports a password its check value refused, and decrypted
        // data that fails its checksum, alike. A session that knows the
        // member tells them apart (`RarSession::password_failure`).
        ErrorKind::BadPassword => ArchiveError::WrongPassword {
            entry_id: entry,
            evidence: PasswordEvidence::Checksum,
        },
        ErrorKind::Cancelled => ArchiveError::Cancelled,
        ErrorKind::SourceChanged => ArchiveError::SourceChanged,
        ErrorKind::ResourceLimit => ArchiveError::LimitExceeded(message),
        ErrorKind::UnsupportedFormat | ErrorKind::UnsupportedFeature => {
            ArchiveError::Unsupported(message)
        }
        ErrorKind::Io => ArchiveError::Io(message),
        // rars's own checksum error already says so, after the offset of
        // the header when it gives one.
        ErrorKind::ChecksumMismatch if message.contains("checksum mismatch") => {
            ArchiveError::InvalidArchive(message)
        }
        ErrorKind::ChecksumMismatch => {
            ArchiveError::InvalidArchive(format!("checksum mismatch: {message}"))
        }
        _ => ArchiveError::InvalidArchive(message),
    }
}

/// The file as it was opened, to notice a change before reading it again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Stamp {
    length: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn of(file: &File) -> Result<Self, ArchiveError> {
        let metadata = file.metadata()?;
        Ok(Self {
            length: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

/// What opening found when it read the archive comment.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CommentRead {
    /// Read, or there is none.
    Read,
    /// Encrypted: it needs the password.
    Encrypted,
    /// Damaged or larger than ArcForge decodes.
    Unreadable,
}

#[derive(Debug)]
pub(super) struct RarSession {
    path: PathBuf,
    /// The handle the source was opened with: its size and time are checked
    /// before and after every read, and it carries the download mark.
    file: SharedFile,
    stamp: Stamp,
    /// Where rars reads the archive from: after the program of a
    /// self-extracting archive, else 0.
    start: u64,
    archive: Archive,
    members: Vec<ArchiveMember>,
    /// For each member, the earlier member a hard link or copy names.
    sources: Vec<Option<usize>>,
    /// For each member, the member whose data it reads.
    data: Vec<Option<usize>>,
    /// For each member, the largest earlier file a read of it decodes
    /// first: in a solid archive, rars decodes every file before the one
    /// it reads, each under the preview's size limit.
    solid_before: Vec<u64>,
    /// For each member, the memory a read of it takes for the RAR 5 or 7
    /// window, as [`window_needs`] counts it.
    window_needs: Vec<u64>,
    detected: Option<FilenameEncoding>,
    comment: Option<Vec<u8>>,
    facts: ArchiveFacts,
    /// Bytes rars has read from the archive file, for the read totals and
    /// the read limit of a stream.
    read: Arc<AtomicU64>,
    /// What `read` was when the open ended.
    opened_read: u64,
    /// The opened file, to check that the path still names it.
    identity: Handle,
    /// The metadata revision the snapshot carries.
    revision: String,
    /// Why Save is turned off for this archive, if it is.
    edit_blocker: Option<String>,
    /// The folder separator RAR 1.5 to 4 names in this archive use, if any
    /// name has one.
    legacy_separator: Option<u8>,
    /// The password the user gave for this document, and whether a check
    /// value accepted it. Shared with the snapshots and reader threads of
    /// this document only; zeroed when the last of them drops it.
    password: Mutex<Option<SessionPassword>>,
    /// The volumes, when the archive is a volume set (#84). `archive` is
    /// then its first volume, and `members` the set's members with each
    /// split member folded into one.
    volumes: Option<Arc<volumes::VolumeSet>>,
    /// The keys the archive's parse derived and its reads derive, shared
    /// with the archive: a password checked against a file's check value
    /// is not derived again to read the file.
    keys: Arc<KeyCache>,
    /// What sees the derivations of `keys`.
    key_watch: KeyWatch,
}

/// What sees the key derivations of one archive's key cache, which the
/// archive keeps: each operation that may derive a key watches it while it
/// runs, with its progress sink and its Cancel. The open watches with its
/// sink; a later password check or check of the headers with an inactive
/// sink. When no operation watches, a derivation runs unseen, so the cache
/// never holds a finished operation's sink.
///
/// Operations of one session may run at once, and one derivation can serve
/// several of them: rars derives a key once for every caller that waits
/// for it, and may derive on its own threads. So each watch reports every
/// derivation, and a derivation stops only once every operation watching
/// is canceled. An operation canceled while another still watches returns
/// once the derivation it waits for ends, which is at most a few seconds
/// for the largest count RAR allows.
#[derive(Clone, Default)]
struct KeyWatch(Arc<Mutex<Vec<KeyWatcher>>>);

/// One operation watching a key cache.
struct KeyWatcher {
    id: u64,
    sink: OpenProgressSink,
    cancel: CancellationToken,
}

impl std::fmt::Debug for KeyWatch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("KeyWatch")
            .field(&self.watchers())
            .finish()
    }
}

/// Numbers each watch, so a watch that ends removes only itself.
static NEXT_WATCH: AtomicU64 = AtomicU64::new(0);

impl KeyWatch {
    /// A key cache this watch sees.
    fn cache(&self) -> Arc<KeyCache> {
        let watch = self.clone();
        Arc::new(KeyCache::new().with_observer(move |progress| watch.observe(progress)))
    }

    fn observe(&self, progress: KeyDerivationProgress) -> ControlFlow<()> {
        let watchers = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if watchers.is_empty() {
            return ControlFlow::Continue(());
        }
        if watchers.iter().all(|watcher| watcher.cancel.is_cancelled()) {
            return ControlFlow::Break(());
        }
        let sample = OpenProgress::steps(OpenPhase::Password, progress.done, Some(progress.total));
        for watcher in watchers.iter() {
            if progress.done == progress.total {
                watcher.sink.finish(sample);
            } else {
                watcher.sink.report(sample);
            }
        }
        ControlFlow::Continue(())
    }

    fn watchers(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    /// Report to `sink` and stop on `cancel` until the guard drops.
    fn watch(&self, sink: &OpenProgressSink, cancel: &CancellationToken) -> KeyWatching<'_> {
        let id = NEXT_WATCH.fetch_add(1, Ordering::Relaxed);
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(KeyWatcher {
                id,
                sink: sink.clone(),
                cancel: cancel.clone(),
            });
        KeyWatching { watch: self, id }
    }
}

/// One operation watching a cache's derivations, until dropped.
struct KeyWatching<'a> {
    watch: &'a KeyWatch,
    id: u64,
}

impl Drop for KeyWatching<'_> {
    fn drop(&mut self) {
        self.watch
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|watcher| watcher.id != self.id);
    }
}

/// The password a session keeps.
#[derive(Debug)]
struct SessionPassword {
    password: ArchivePassword,
    checked: bool,
}

/// The opened archive file, which the session shares with the reader that
/// rars keeps, so that both read another handle to the file once a save has
/// published it ([`ArchiveSession::hold_file`]). rars seeks before every
/// read, and holds a lock of its own meanwhile.
#[derive(Clone, Debug)]
struct SharedFile(Arc<Mutex<File>>);

impl SharedFile {
    fn new(file: File) -> Self {
        Self(Arc::new(Mutex::new(file)))
    }

    fn handle(&self) -> MutexGuard<'_, File> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn replace(&self, file: File) {
        *self.handle() = file;
    }
}

/// The archive file as rars reads it, counting the bytes. Positions count
/// from `start`, where the archive begins after a program, so rars reads a
/// self-extracting archive as an archive at the start of a file: its offsets
/// stay relative to the archive, and a save writes the archive alone after
/// the program it copies.
struct Counted {
    file: SharedFile,
    read: Arc<AtomicU64>,
    start: u64,
    /// Where in the archive the next read starts, once a seek has said.
    position: Option<u64>,
    progress: HeaderProgress,
}

impl Read for Counted {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.file.handle().read(buffer)?;
        self.read.fetch_add(count as u64, Ordering::Relaxed);
        if let Some(position) = &mut self.position {
            *position = position.saturating_add(count as u64);
            self.progress.report(*position);
        }
        Ok(count)
    }
}

/// How far into the archive rars has read headers while it opens. The
/// readers rars keeps for later reads hold a clone, so [`Self::stop`] lets
/// go of the sink once the headers are read.
#[derive(Clone, Default)]
struct HeaderProgress(Option<Arc<HeaderSink>>);

/// The open's sink and the report each read fills in with its position,
/// with the archive's length as its total, until the headers are read.
type HeaderSink = Mutex<Option<(OpenProgressSink, OpenProgress)>>;

impl HeaderProgress {
    fn new(sink: &OpenProgressSink, length: Option<u64>) -> Self {
        Self::of(sink, OpenProgress::bytes(OpenPhase::Reading, 0, length))
    }

    /// Reports like `report`, with the position as its bytes.
    fn of(sink: &OpenProgressSink, report: OpenProgress) -> Self {
        Self(
            sink.is_active()
                .then(|| Arc::new(Mutex::new(Some((sink.clone(), report))))),
        )
    }

    fn report(&self, position: u64) {
        let Some(shared) = &self.0 else {
            return;
        };
        if let Some((sink, report)) = &*shared.lock().unwrap_or_else(PoisonError::into_inner) {
            let length = report.total_bytes;
            let position = length.map_or(position, |length| position.min(length));
            sink.report(OpenProgress {
                bytes: position,
                ..*report
            });
        }
    }

    fn stop(&self) {
        if let Some(shared) = &self.0 {
            shared.lock().unwrap_or_else(PoisonError::into_inner).take();
        }
    }
}

impl Seek for Counted {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let to = match to {
            SeekFrom::Start(at) => {
                SeekFrom::Start(self.start.checked_add(at).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "seek past the largest offset")
                })?)
            }
            relative => relative,
        };
        let position = self
            .file
            .handle()
            .seek(to)?
            .checked_sub(self.start)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "seek before the start of the archive",
                )
            })?;
        self.position = Some(position);
        Ok(position)
    }
}

impl RarSession {
    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        {
            let file = self.file.handle();
            if Stamp::of(&file)? != self.stamp {
                return Err(ArchiveError::SourceChanged);
            }
        }
        match &self.volumes {
            Some(set) => set.check_unchanged(),
            None => Ok(()),
        }
    }

    /// Open the archive's path again and check that it still names the
    /// opened, unchanged file. The new handle has a file offset of its own.
    /// For a volume set every volume is checked the same way.
    fn reopen(&self) -> Result<File, ArchiveError> {
        let file = super::source::open_regular(&self.path)
            .map_err(|error| super::source::look_failed(&self.path, true, error))?;
        if Handle::from_file(file.try_clone()?)? != self.identity || Stamp::of(&file)? != self.stamp
        {
            return Err(ArchiveError::SourceChanged);
        }
        if let Some(set) = &self.volumes {
            set.check_unchanged()?;
        }
        Ok(file)
    }

    /// The archive whose file headers list member `index`'s first part,
    /// and the member's place among them.
    fn first_part(&self, index: usize) -> (&Archive, usize) {
        self.volumes
            .as_deref()
            .and_then(|set| set.first_part(index))
            .unwrap_or((&self.archive, index))
    }

    /// The RAR 5 file header of member `index`'s first part.
    fn rar5_header(&self, index: usize) -> Option<&rars::rar50::FileHeader> {
        let member = self.members.get(index)?;
        let (archive, at) = self.first_part(index);
        rar5_file(archive, at, member)
    }

    /// Whether member `index` carries a password check value.
    fn has_check_value(&self, index: usize) -> bool {
        let Some(member) = self.members.get(index) else {
            return false;
        };
        let (archive, at) = self.first_part(index);
        has_check_value(archive, at, member)
    }

    fn member(&self, id: EntryId) -> Result<&ArchiveMember, ArchiveError> {
        usize::try_from(id)
            .ok()
            .and_then(|index| self.members.get(index))
            .ok_or(ArchiveError::EntryNotFound(id))
    }

    /// The member whose data `id` reads, and its index: the member itself
    /// for a file or a RAR 2.9 to 4 link, whose target is its data, and the
    /// file it names for a hard link or a file copy. The data must not be
    /// encrypted or split across volumes.
    fn data_member(&self, id: EntryId) -> Result<(usize, &ArchiveMember), ArchiveError> {
        let member = self.member(id)?;
        match member_kind(member) {
            MemberKind::File
            | MemberKind::Link { header: false, .. }
            | MemberKind::Reference { .. } => {}
            MemberKind::Directory => {
                return Err(ArchiveError::Unsupported(
                    "directories have no file data".into(),
                ));
            }
            MemberKind::Link { .. } => {
                return Err(ArchiveError::Unsupported(
                    "a RAR 5 link has no data; its target is in its header".into(),
                ));
            }
            MemberKind::UnknownLink => {
                return Err(ArchiveError::Unsupported(
                    "links of this type are not read".into(),
                ));
            }
        }
        let index = usize::try_from(id)
            .ok()
            .and_then(|index| self.data.get(index).copied().flatten())
            .ok_or_else(|| {
                ArchiveError::Unsupported(
                    "the hard link or copy names no earlier file of its size in the archive".into(),
                )
            })?;
        let member = &self.members[index];
        self.check_data(member, id)?;
        Ok((index, member))
    }

    /// The member whose data `id` reads, as [`Self::data_member`] checks it.
    fn check_readable(&self, id: EntryId) -> Result<&ArchiveMember, ArchiveError> {
        self.data_member(id).map(|(_, member)| member)
    }

    /// The index of the member whose data `id` reads.
    fn data_index(&self, id: EntryId) -> Result<usize, ArchiveError> {
        self.data_member(id).map(|(index, _)| index)
    }

    /// Whether this provider reads the data of `member`, for entry `id`:
    /// encrypted only when the session has a password, not split across
    /// volumes and with a dictionary RAR 7 allows.
    fn check_data(&self, member: &ArchiveMember, id: EntryId) -> Result<(), ArchiveError> {
        if member.meta.is_encrypted && self.password().is_none() {
            return Err(ArchiveError::PasswordRequired { entry_id: Some(id) });
        }
        if self.volumes.is_none() && (member.meta.is_split_before || member.meta.is_split_after) {
            return Err(ArchiveError::Unsupported(
                "the entry continues in another volume of a set this archive was not opened with"
                    .into(),
            ));
        }
        if let Some(dictionary) = dictionary_bytes(member).filter(|&size| size > DICTIONARY_MAX) {
            return Err(dictionary_past_max(dictionary));
        }
        Ok(())
    }

    /// The memory a read of the member at `index` takes for its window,
    /// the members a solid archive decodes before it included.
    pub(super) fn window_need(&self, index: usize) -> u64 {
        self.window_needs.get(index).copied().unwrap_or(0)
    }

    /// Whether a read of the member at `index` may take the memory its
    /// window needs: what `memory` allows, and past [`UNASKED_WINDOW`] only
    /// once the user has agreed, as RAR reads a dictionary over 4 GiB only
    /// when allowed. Checked before rars decodes anything for it.
    pub(super) fn check_memory(
        &self,
        index: usize,
        memory: DecoderMemory,
    ) -> Result<(), ArchiveError> {
        check_window(self.window_need(index), memory)
    }

    /// Another handle to the session's password, for one read.
    pub(super) fn password(&self) -> Option<ArchivePassword> {
        self.password
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|kept| kept.password.share())
    }

    /// After the member at `index` decoded with `used` and matched its
    /// checksum: if the member is encrypted, `used` is right, which is the
    /// only check a RAR 1.5-4 file has. A password the session no longer
    /// holds says nothing about the one it holds now, and an empty file
    /// decrypts nothing.
    pub(super) fn password_proven(&self, index: usize, used: Option<&ArchivePassword>) {
        let (Some(member), Some(used)) = (self.members.get(index), used) else {
            return;
        };
        if !member.meta.is_encrypted || member.meta.unpacked_size == 0 || !data_is_checked(member) {
            return;
        }
        if let Some(kept) = self
            .password
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
            && kept.password.same(used)
        {
            kept.checked = true;
        }
    }

    fn keep_password(&self, password: &ArchivePassword, checked: bool) {
        *self.password.lock().unwrap_or_else(PoisonError::into_inner) = Some(SessionPassword {
            password: password.share(),
            checked,
        });
    }

    /// The error for a member that failed with `error` while it was read
    /// with the session's password. rars reports a password its check
    /// value refused and decrypted data that fails its checksum alike; for
    /// a RAR 5 file with a check value, checking the password again tells
    /// them apart, so a right password with damaged data is reported as
    /// damage, not as a wrong password.
    pub(super) fn password_failure(&self, error: ArchiveError) -> ArchiveError {
        let ArchiveError::WrongPassword {
            entry_id: Some(id),
            evidence: PasswordEvidence::Checksum,
        } = error
        else {
            return error;
        };
        let (Ok(index), Some(password)) = (self.data_index_unchecked(id), self.password()) else {
            return error;
        };
        let Some(file) = self.rar5_header(index) else {
            return error;
        };
        match file.password_matches_with(password.expose(), &self.keys) {
            Ok(Some(false)) => ArchiveError::WrongPassword {
                entry_id: Some(id),
                evidence: PasswordEvidence::CheckValue,
            },
            Ok(Some(true)) => ArchiveError::InvalidArchive(format!(
                "entry {id} is damaged: the password is right, but its decrypted data fails its checksum"
            )),
            _ => error,
        }
    }

    /// Whether rars decodes the members before one to read it, as in a solid
    /// archive.
    fn reads_in_order(&self) -> bool {
        match &self.volumes {
            Some(set) => set.archives.iter().any(Archive::is_solid),
            None => self.archive.is_solid(),
        }
    }

    /// The data of the member at `index`, for `entry`. In a solid archive
    /// rars goes on past the damaged members before it with the solid state it
    /// has, as in an extraction and a test, and the checksum of the member
    /// says whether it is right.
    fn read_member(
        &self,
        entry: EntryId,
        index: usize,
        options: ArchiveReadOptions<'_>,
    ) -> Result<Vec<u8>, ArchiveError> {
        #[derive(Default)]
        struct Failures {
            first: Option<ArchiveError>,
            /// The error of the last member, if that one failed.
            last: Option<ArchiveError>,
        }
        // rars gives the result of each member in archive order and stops
        // after this one, so the last result is that of this member.
        let failures = Mutex::new(Failures::default());
        let failed = |_: &ArchiveMember, error: &rars::Error| {
            let mut failures = failures.lock().unwrap_or_else(PoisonError::into_inner);
            let failure = map_error(error, Some(entry));
            failures.first.get_or_insert_with(|| failure.clone());
            failures.last = Some(failure);
            Ok(match error.kind() {
                // A failed read says nothing about the data of the files.
                ErrorKind::Io | ErrorKind::SourceChanged => ExtractionErrorAction::Abort,
                _ => ExtractionErrorAction::Continue,
            })
        };
        let verified = || {
            failures.lock().unwrap_or_else(PoisonError::into_inner).last = None;
            Ok(())
        };
        // With a handler rars checks the password on other encrypted files
        // first, which a read of one file alone does not need.
        let options = if self.reads_in_order() {
            options
                .with_member_error_handler(&failed)
                .with_member_verified(&verified)
        } else {
            options
        };
        let bytes = match &self.volumes {
            Some(set) => volumes::read_member(set, index, options),
            None => self.archive.read_member_at_with_options(index, options),
        }
        .map_err(|error| map_error(&error, Some(entry)))?;
        let Failures { first, last } = failures
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner);
        let unchecked = first.is_some() && !data_is_checked(&self.members[index]);
        match (
            last.or_else(|| unchecked.then(|| after_damage(entry))),
            first,
        ) {
            // A member before this one is in a method that rars does not
            // read, so its history is missing and not damaged.
            (
                Some(ArchiveError::InvalidArchive(_)),
                Some(unread @ ArchiveError::Unsupported(_)),
            ) => Err(unread),
            (Some(error), _) => Err(error),
            (None, _) => bytes.ok_or(ArchiveError::EntryNotFound(entry)),
        }
    }

    /// The index of the member whose data `id` reads, without checking
    /// that it can be read.
    fn data_index_unchecked(&self, id: EntryId) -> Result<usize, ArchiveError> {
        usize::try_from(id)
            .ok()
            .and_then(|index| self.data.get(index).copied().flatten())
            .ok_or(ArchiveError::EntryNotFound(id))
    }

    /// Where the archive starts in the file: after the program of a
    /// self-extracting archive, else 0.
    fn archive_start(&self) -> u64 {
        self.start.saturating_add(self.archive.sfx_offset() as u64)
    }

    fn format_details(&self) -> Vec<FormatDetail> {
        let facts = &self.facts;
        let mut details = Vec::new();
        let mut push = |label, value: String| details.push(FormatDetail::new(label, value));
        push("Version", facts.version.to_owned());
        let start = self.archive_start();
        if start != 0 {
            push("Self-extracting", "Yes".to_owned());
            push(
                "Archive starts at",
                format!("byte {}", super::source::group_digits(start)),
            );
        }
        if let Some(set) = &self.volumes {
            for (label, value) in set.details() {
                push(label, value);
            }
        }
        push("Solid", if facts.solid { "Yes" } else { "No" }.to_owned());
        push(
            "Recovery record",
            if facts.recovery_record { "Yes" } else { "No" }.to_owned(),
        );
        if facts.locked {
            push("Locked", "Yes".to_owned());
        }
        let mut ciphers: Vec<&str> = self
            .members
            .iter()
            .filter(|member| member.meta.is_encrypted)
            .map(cipher_name)
            .collect();
        ciphers.dedup();
        push(
            "Content encryption",
            if ciphers.is_empty() {
                "No".to_owned()
            } else {
                format!(
                    "{} of {} entries, {}",
                    facts.encrypted_members,
                    self.members.len(),
                    ciphers.join(", ")
                )
            },
        );
        push(
            "Header encryption",
            if facts.headers_encrypted {
                "Yes; names and the list of entries are encrypted"
            } else {
                "No"
            }
            .to_owned(),
        );
        if facts.needs_password()
            && let Some(summary) = self.password_status().summary(facts.headers_encrypted)
        {
            push("Password", summary.to_owned());
        }
        if let Some(largest) = self.members.iter().filter_map(dictionary_bytes).max() {
            push("Dictionary", size_text(largest));
        }
        if let Some(encoding) = self.detected {
            push("Detected name encoding", format!("{encoding:?}"));
        }
        details
    }

    fn entry_details(&self, id: EntryId) -> Vec<FormatDetail> {
        let Ok(member) = self.member(id) else {
            return Vec::new();
        };
        let mut details = Vec::new();
        let mut push = |label, value: String| details.push(FormatDetail::new(label, value));
        if let Some(set) = &self.volumes
            && let Some((label, value)) = usize::try_from(id)
                .ok()
                .and_then(|index| set.member_details(index))
        {
            push(label, value);
        }
        if let Some(level) = method_level(member).filter(|_| !member.meta.is_directory) {
            push(
                "Method",
                match level {
                    0 => "Store",
                    1 => "Fastest",
                    2 => "Fast",
                    3 => "Normal",
                    4 => "Good",
                    _ => "Best",
                }
                .to_owned(),
            );
        }
        if let Some(dictionary) = dictionary_bytes(member) {
            push("Dictionary", size_text(dictionary));
        }
        push(
            "Solid",
            if member.is_solid() { "Yes" } else { "No" }.to_owned(),
        );
        if let ArchiveMemberDetail::Rar50Plus {
            hash: Some(ArchiveMemberHash::Blake2sp(hash)),
            ..
        } = &member.detail
        {
            push("BLAKE2sp", hex(hash));
        }
        if let Some(host) = member.meta.host_os {
            push("Host OS", host_os_name(member.meta.family, host).to_owned());
        }
        if let ArchiveMemberDetail::Rar50Plus {
            redirection: Some(redirection),
            ..
        } = &member.detail
        {
            let kind = match redirection.redirection_type {
                1 => "Unix symbolic link",
                2 => "Windows symbolic link",
                3 => "Windows junction",
                4 => "Hard link",
                5 => "File copy",
                _ => "Unknown link",
            };
            push("Link", kind.to_owned());
            // Raw text from the file; display escapes it.
            push(
                "Target",
                String::from_utf8_lossy(&redirection.target_name).into_owned(),
            );
        }
        details
    }
}

fn host_os_name(family: ArchiveFamily, host: u64) -> &'static str {
    match (family, host) {
        (ArchiveFamily::Rar50Plus, 0) => "Windows",
        (ArchiveFamily::Rar50Plus, 1) => "Unix",
        (_, 0) => "MS-DOS",
        (_, 1) => "OS/2",
        (_, 2) => "Windows",
        (_, 3) => "Unix",
        (_, 4) => "Mac OS",
        (_, 5) => "BeOS",
        _ => "Unknown",
    }
}

/// A size as Info shows it: whole KiB, MiB or GiB where it divides evenly.
pub(in crate::archive) fn size_text(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    const GIB: u64 = MIB * 1024;
    if bytes >= GIB && bytes.is_multiple_of(GIB) {
        format!("{} GiB", bytes / GIB)
    } else if bytes >= MIB && bytes.is_multiple_of(MIB) {
        format!("{} MiB", bytes / MIB)
    } else if bytes >= KIB && bytes.is_multiple_of(KIB) {
        format!("{} KiB", bytes / KIB)
    } else {
        format!("{bytes} bytes")
    }
}

/// For each member, the largest file before it, when the archive is solid:
/// a read of one file decodes every file before it, and each of those is
/// held to the output limit of the read.
fn largest_before(members: &[ArchiveMember], solid: bool) -> Vec<u64> {
    let mut largest = 0_u64;
    members
        .iter()
        .map(|member| {
            let before = largest;
            if solid && member.meta.has_payload() {
                largest = largest.max(member.meta.unpacked_size);
            }
            before
        })
        .collect()
}

impl ArchiveSession for RarSession {
    fn hold_file(&mut self, file: File) -> Result<(), ArchiveError> {
        self.identity = Handle::from_file(file.try_clone()?)?;
        self.file.replace(file);
        Ok(())
    }

    fn solid_group(&self, entry: EntryId) -> Option<u64> {
        let member = self.member(entry).ok()?;
        (self.facts.solid && has_data(member)).then_some(0)
    }

    fn source_length(&self) -> Option<u64> {
        self.volumes.as_ref().map(|set| set.total_length())
    }

    fn damage(&self) -> Option<String> {
        let archives = self
            .volumes
            .as_ref()
            .map_or(std::slice::from_ref(&self.archive), |set| &set.archives);
        if archives
            .iter()
            .any(|archive| archive.truncation().is_some())
        {
            return Some("the archive ends before its last header".into());
        }
        archives
            .iter()
            .any(|archive| !archive.header_damage().is_empty())
            .then(|| "the archive has damaged headers".into())
    }

    fn unlisted_part(&self) -> Option<String> {
        self.damage().or_else(|| {
            (self.volumes.is_none() && self.facts.volume)
                .then(|| "the file is one volume of a set that was not read".into())
        })
    }

    fn volume_files(&self) -> Vec<PathBuf> {
        self.volumes.as_ref().map_or_else(Vec::new, |set| {
            set.volumes
                .iter()
                .map(|volume| volume.file.path().to_owned())
                .collect()
        })
    }

    fn metadata_properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let legacy = self
            .members
            .first()
            .is_some_and(|member| member.meta.family != ArchiveFamily::Rar50Plus);
        let decoded_comment = self.comment.as_deref().and_then(|comment| {
            if legacy {
                std::str::from_utf8(comment)
                    .ok()
                    .map(str::to_owned)
                    .or_else(|| super::names::decode(comment, FilenameEncoding::Cp437))
            } else {
                std::str::from_utf8(comment).ok().map(str::to_owned)
            }
        });
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(self.facts.headers_encrypted),
            volume_count: entry.is_none().then(|| {
                self.volumes.as_ref().map_or(1, |set| {
                    u32::try_from(set.volumes.len()).unwrap_or(u32::MAX)
                })
            }),
            comment_encoding: decoded_comment
                .as_ref()
                .filter(|_| entry.is_none())
                .map(|_| {
                    if legacy {
                        "OEM code page or UTF-8"
                    } else {
                        "UTF-8"
                    }
                }),
            decoded_comment: decoded_comment.filter(|_| entry.is_none()),
            format_details: match entry {
                None => self.format_details(),
                Some(id) => self.entry_details(id),
            },
        }
    }

    fn verify_metadata(
        &self,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        self.check_unchanged()?;
        let token = ReadCancellation::from_flag(cancel.shared_flag());
        let file = SharedFile::new(self.reopen()?);
        let password = self.password();
        // The headers are parsed again through the session's keys: a key
        // the open derived is not derived again for each volume, and one
        // that must be stops on this check's Cancel.
        let _watching = self.key_watch.watch(&OpenProgressSink::default(), cancel);
        let mut options = ArchiveReadOptions::new()
            .with_cancellation(&token)
            .with_keys(&self.keys)
            .with_max_header_count(limits.max_entries.saturating_add(16))
            .with_max_header_bytes(limits.max_metadata_bytes);
        options.password = password.as_ref().map(ArchivePassword::expose);
        let members: Vec<ArchiveMember> = match &self.volumes {
            Some(set) => set.reparse(options)?,
            None => parse_at(
                &file,
                self.start,
                &Arc::default(),
                options,
                &OpenProgressSink::default(),
            )
            .map_err(|error| {
                map_header_error(&file.handle(), self.start, &error, &AtomicU64::new(0))
            })?
            .members()
            .collect(),
        };
        if members != self.members {
            return Err(ArchiveError::SourceChanged);
        }
        self.check_unchanged()
    }

    fn check_entry(&self, access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        let kind = member_kind(self.member(id)?);
        match access {
            // A hard link or copy previews the file it names; a link is
            // not opened as a document.
            EntryAccess::Preview => {
                if matches!(kind, MemberKind::Link { .. }) {
                    return Err(ArchiveError::Unsupported("links are not previewed".into()));
                }
                self.data_member(id).map(|_| ())
            }
            // Extraction creates a RAR 5 link from its header, and reads a
            // RAR 4 link's target as its data, never writing it as a file.
            EntryAccess::Extract => match kind {
                MemberKind::Directory | MemberKind::Link { header: true, .. } => Ok(()),
                _ => self.data_member(id).map(|_| ()),
            },
        }
    }

    /// A window that is larger than any RAR reads. A file that continues in a
    /// volume that is not there is no such file: the set has to be complete.
    fn unread_reason(&self, id: EntryId) -> Option<Cow<'_, str>> {
        let index = usize::try_from(id).ok()?;
        let member = self.members.get((*self.data.get(index)?)?)?;
        let dictionary = dictionary_bytes(member).filter(|&size| size > DICTIONARY_MAX)?;
        unread(&dictionary_past_max(dictionary))
    }

    fn unlock(
        &self,
        password: &ArchivePassword,
        entry: Option<EntryId>,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        if !self.facts.needs_password() {
            return Ok(());
        }
        // The file the user asked for, else the first encrypted file whose
        // check value can say whether the password is right.
        let wanted = entry
            .and_then(|id| self.data_index_unchecked(id).ok())
            .filter(|&index| self.has_check_value(index));
        let candidate =
            wanted.or_else(|| (0..self.members.len()).find(|&index| self.has_check_value(index)));
        cancel.check()?;
        // The check watches the derivation for its own Cancel, beside an
        // open that checks the password it was given.
        let _watching = self.key_watch.watch(&OpenProgressSink::default(), cancel);
        let checked = match candidate.and_then(|index| self.rar5_header(index)) {
            Some(file) => match file
                .password_matches_with(password.expose(), &self.keys)
                .map_err(|error| map_error(&error, entry))?
            {
                Some(true) => true,
                Some(false) => {
                    return Err(ArchiveError::WrongPassword {
                        entry_id: entry,
                        evidence: PasswordEvidence::CheckValue,
                    });
                }
                None => false,
            },
            None => false,
        };
        cancel.check()?;
        self.keep_password(password, checked);
        Ok(())
    }

    fn forget_password(&self) {
        if !self.facts.headers_encrypted {
            let forgotten = self
                .password
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            // Nor do the keys derived from it stay.
            if let Some(forgotten) = forgotten {
                self.keys.forget(forgotten.password.expose());
            }
        }
    }

    fn password_for_reopen(&self) -> Option<ArchivePassword> {
        self.password()
    }

    fn recovery_data(&self) -> RecoveryData {
        RecoveryData {
            record: self.facts.recovery_record,
            volume_set: self.facts.volume || self.volumes.is_some(),
        }
    }

    #[cfg(target_os = "macos")]
    fn reopen_for_repair(&self) -> Result<File, ArchiveError> {
        self.reopen()
    }

    fn password_status(&self) -> PasswordStatus {
        if !self.facts.needs_password() {
            return PasswordStatus::NotNeeded;
        }
        match &*self.password.lock().unwrap_or_else(PoisonError::into_inner) {
            None => PasswordStatus::Missing,
            Some(kept) if kept.checked => PasswordStatus::Checked,
            Some(_) => PasswordStatus::Unchecked,
        }
    }

    fn reinterpret(
        &self,
        policy: &FilenamePolicy,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<ArchiveEntry>, ArchiveError> {
        policy.validate().map_err(ArchiveError::Unsupported)?;
        build_entries(
            &self.members,
            &self.sources,
            policy,
            self.detected,
            cancel,
            progress,
        )
    }

    fn bytes_read_opening(&self) -> Option<u64> {
        Some(self.opened_read)
    }

    fn preview_within(&self, entry: EntryId, limits: &ArchiveLimits) -> bool {
        let Ok((index, _)) = self.data_member(entry) else {
            return true;
        };
        self.solid_before
            .get(index)
            .is_none_or(|&bytes| bytes <= limits.max_preview_bytes)
    }

    fn preview(
        &self,
        entry: EntryId,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.check_entry(EntryAccess::Preview, entry)?;
        let (index, member) = self.data_member(entry)?;
        if member.meta.unpacked_size > limits.max_preview_bytes {
            return Err(ArchiveError::LimitExceeded(format!(
                "entry needs {} bytes; whole-entry preview limit is {} bytes",
                member.meta.unpacked_size, limits.max_preview_bytes
            )));
        }
        self.check_memory(index, limits.decoder_memory)?;
        self.check_unchanged()?;
        let token = ReadCancellation::from_flag(cancel.shared_flag());
        let password = self.password();
        // A solid member needs the members before it decoded; that work
        // counts against the compressed preview budget.
        let mut options = ArchiveReadOptions::new()
            .with_cancellation(&token)
            .with_max_member_output_bytes(limits.max_preview_bytes)
            .with_max_rar50_dictionary_bytes(DICTIONARY_MAX)
            .with_solid_skip_budget(
                limits
                    .max_preview_compressed_bytes
                    .max(limits.max_read_bytes),
            );
        options.password = password.as_ref().map(ArchivePassword::expose);
        let bytes = self
            .read_member(entry, index, options)
            .map_err(|error| self.password_failure(error))?;
        self.reopen()?;
        self.password_proven(index, password.as_ref());
        cancel.check()?;
        Ok(bytes)
    }

    // The Mac Inspector distinguishes an intact read from verified data.
    // Both checks are optional in RAR 5. A copy takes its data and its
    // verification from the original member, not the reference header.
    #[cfg(target_os = "macos")]
    fn preview_with_integrity(
        &self,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _progress: &OpenProgressSink,
    ) -> Result<(Vec<u8>, bool), ArchiveError> {
        let bytes = self.preview(entry, policy, limits, cancel)?;
        let (_, member) = self.data_member(entry)?;
        Ok((bytes, data_is_checked(member)))
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        cancel.check()?;
        self.check_unchanged()?;
        Ok(Box::new(stream::RarEntries::new(self, limits, cancel)))
    }

    fn check_rename(&self, entry: EntryId, name: &str) -> Result<(), ArchiveError> {
        rewrite::check_rename(self, entry, name)
    }

    fn check_archive_comment(&self, comment: &str) -> Result<(), ArchiveError> {
        rewrite::check_comment(self, comment)
    }

    fn archive_comment_limit(&self) -> Option<usize> {
        Some(rewrite::comment_limit(self))
    }

    fn disabled_reason(&self, capability: ArchiveCapability) -> Option<String> {
        if capability == ArchiveCapability::Repair {
            let data = self.recovery_data();
            return (!data.record && !data.volume_set).then(|| {
                "this RAR archive has no recovery record and is not a volume set, so it has no recovery data to repair it from".to_owned()
            });
        }
        // The edit blocker turns off editing and saving, not reading.
        matches!(
            capability,
            ArchiveCapability::Delete
                | ArchiveCapability::Rename
                | ArchiveCapability::EditComment
                | ArchiveCapability::NewFolder
                | ArchiveCapability::AddFiles
                | ArchiveCapability::CopyEntries
                | ArchiveCapability::ConvertFilenames
                | ArchiveCapability::SaveCopy
                | ArchiveCapability::ReplaceArchive
        )
        .then_some(self.edit_blocker.as_ref())
        .flatten()
        .map(|reason| format!("this RAR archive cannot be edited: {reason}"))
    }

    /// The ZIP write profile does not cover this save.
    fn save_limits(&self, _profile: &StreamLimits) -> StreamLimits {
        StreamLimits::user_started()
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
        progress: &super::WorkProgressSink,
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
}
