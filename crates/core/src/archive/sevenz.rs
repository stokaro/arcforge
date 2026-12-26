//! The in-process 7z reader. Metadata comes from sevenz-rust2; entry I/O
//! uses one bounded decoder cursor so consecutive solid members cost one pass.

mod aes;
mod create;
mod header;
mod options;
mod program;
mod rewrite;
mod sfx;
mod stream;

pub(super) use create::{
    check_creation, create_archive, create_guarded, create_parts, new_destination,
};
pub use options::{
    SEVENZ_CREATE_POLICY, SEVENZ_DEFAULT_LEVEL, SEVENZ_DICTIONARIES, SEVENZ_LEVELS, SEVENZ_THREADS,
    SOLID_BLOCK_BYTES, SevenZipWriteOptions,
};
#[cfg(test)]
pub(in crate::archive) use rewrite::before_next_publish;
pub use rewrite::{SEVENZ_REWRITE_POLICY, SEVENZ_UPDATE_POLICY};
pub(super) use sfx::check_destination as check_self_extracting_destination;
#[cfg(test)]
pub(in crate::archive) use sfx::with_program as with_self_extracting_program;

use std::fmt::Write as _;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use aes::Password;
use header::Skipped;
use same_file::Handle;
use sevenz_rust2::{Archive, ArchiveEntry as SevenZipEntry, Block, Coder, EncoderMethod};
use sha2::Sha256;

use super::diagnosis::program_kind;
use super::provider::{BudgetReader, StagingZip};
use super::registry::{ArchivePlacement, ProgramArchive, ProgramSearch};
use super::source::{ReadMeter, ReadSource, SidecarAccess, SourceWindow};
use super::{
    ArchiveCapability, ArchiveContents, ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword,
    ArchiveProvider, CancellationToken, DecoderMemory, EntryChecksum, EntryFacts, EntryId,
    EntryKind, EntryLink, FilenamePolicy, FormatCapabilities, MetadataAction, MetadataField,
    MetadataOperation, MetadataPolicy, MetadataRule, MetadataRuleGroup, MetadataScope,
    ModifiedTime, NameProvenance, NameResolution, NameState, OpenPhase, OpenProgress,
    OpenProgressSink, OpenedArchive, PasswordEvidence, ProviderDescriptor, ProviderSource,
    StreamLimits,
};

pub(super) const PROVIDER: &str = "sevenz-rust2";
pub(super) const VERSION: &str = "0.30.0";
/// The methods ArcForge decodes. Each is read through ArcForge's own chain
/// of decoders, with at most one AES-256 layer below it and one
/// length-preserving filter above it.
const CODECS: &[&str] = &["stored", "lzma", "lzma2", "bzip2", "deflate"];
/// The methods ArcForge writes: decoding a method never implies writing it.
const WRITE_CODECS: &[&str] = &["stored", "lzma2"];
const HEADER_BYTES: u64 = 32;
// The metadata parser allocates record arrays in proportion to the decoded
// header. This is the allowance of limits with a metadata budget, as in
// background work. An open the user started has no metadata budget
// (`ArchiveLimits::user_started`): its header takes the memory it needs,
// as a decoder does (`header_memory`).
const HEADER_MEMORY_KIB: usize = 2 * 1024;

const EXTRACT: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extract regular data and folders using the destination defaults.",
    &[],
);
const EXTRACT_WITH_METADATA: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::ExtractWithMetadata,
    "Restore recorded modification times on verified files and folders.",
    &[MetadataRuleGroup {
        scope: MetadataScope::ExtractionOutputs,
        rules: &[MetadataRule {
            field: MetadataField::ModificationTime,
            action: MetadataAction::Preserve,
            description: "Restore the recorded UTC modification time after verification.",
        }],
    }],
);

pub(super) struct SevenZipProvider;

impl ArchiveProvider for SevenZipProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let codecs: Vec<_> = CODECS.iter().map(|codec| (*codec).to_owned()).collect();
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: VERSION.into(),
            variants: vec![FormatCapabilities {
                id: "7z".into(),
                label: "7z".into(),
                extension: "7z".into(),
                operations: vec![
                    ArchiveCapability::List,
                    ArchiveCapability::Info,
                    ArchiveCapability::Preview,
                    ArchiveCapability::Extract,
                    ArchiveCapability::Test,
                    ArchiveCapability::Hash,
                    ArchiveCapability::Create,
                    ArchiveCapability::Delete,
                    ArchiveCapability::Rename,
                    ArchiveCapability::ChangePassword,
                    ArchiveCapability::NewFolder,
                    ArchiveCapability::AddFiles,
                    ArchiveCapability::SaveCopy,
                    ArchiveCapability::ReplaceArchive,
                ],
                preview_compression: codecs.clone(),
                extraction_compression: codecs,
                write_compression: WRITE_CODECS
                    .iter()
                    .map(|codec| (*codec).to_owned())
                    .collect(),
                encrypted_content: true,
                write_encryption: vec!["aes-256".into()],
                encrypted_headers: true,
                multi_disk: false,
                solid_streams: true,
                metadata_policies: vec![
                    EXTRACT,
                    EXTRACT_WITH_METADATA,
                    SEVENZ_CREATE_POLICY,
                    SEVENZ_UPDATE_POLICY,
                    SEVENZ_REWRITE_POLICY,
                ],
                write: true,
            }],
        }
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        prefix.starts_with(b"7z\xbc\xaf\x27\x1c")
    }

    /// A self-extracting 7z is a program with the archive after it (#120).
    fn recognizes_after_program(&self, prefix: &[u8]) -> bool {
        program_kind(prefix).is_some()
    }

    /// The same search [`Self::open_after_program`] makes, for detection:
    /// the program's headers, then at most 64 KiB after its end, and the
    /// headers of each candidate.
    fn locate_after_program(
        &self,
        file: &File,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<ProgramSearch, ArchiveError> {
        let mut search = program::Search::new(file, limits, cancel, progress)?;
        let found = search.locate()?;
        Ok(ProgramSearch {
            bytes_read: search.read,
            archive: found.map_or(ProgramArchive::None, ProgramArchive::At),
        })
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
        self.open_after_program_with_progress(source, policy, limits, cancel, password, &progress)
    }

    fn open_after_program_with_progress(
        &self,
        source: ProviderSource,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        let mut search = program::Search::new(&source.file, limits, cancel, progress)?;
        let found = search.locate();
        source.meter.add(search.read);
        let Some(start) = found? else {
            return Ok(None);
        };
        self.open_at(source, start, limits, cancel, password, progress)
            .map(Some)
    }

    /// Where detection found the archive after a program, the open starts
    /// there, once its headers check out again, and does not search the
    /// program again.
    fn open_with_sidecars(
        &self,
        source: ProviderSource,
        placement: ArchivePlacement,
        _sidecars: Option<&SidecarAccess>,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        match placement {
            ArchivePlacement::Whole => self
                .open_with_progress(source, policy, limits, cancel, password, progress)
                .map(Some),
            ArchivePlacement::AfterProgram { start: Some(start) } => {
                let mut search = program::Search::new(&source.file, limits, cancel, progress)?;
                let checked = search.checks_out(start);
                source.meter.add(search.read);
                if !checked? {
                    return Err(ArchiveError::SourceChanged);
                }
                self.open_at(source, start, limits, cancel, password, progress)
                    .map(Some)
            }
            ArchivePlacement::AfterProgram { start: None } => self
                .open_after_program_with_progress(
                    source, policy, limits, cancel, password, progress,
                ),
        }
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
        let progress = OpenProgressSink::default();
        self.open_with_progress(source, policy, limits, cancel, password, &progress)
    }

    fn open_with_progress(
        &self,
        source: ProviderSource,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_at(source, 0, limits, cancel, password, progress)
    }

    fn reads_sets(&self) -> bool {
        true
    }

    fn open_set(
        &self,
        selected: ProviderSource,
        set: Arc<dyn ReadSource>,
        meter: &ReadMeter,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        let ProviderSource { path, file, .. } = selected;
        let (contents, mut session, _) = open_parts(
            &set,
            &path,
            file,
            limits,
            cancel,
            password,
            Some(meter.clone()),
            progress,
        )?;
        session.set = Some(set);
        Self::opened(contents, session, limits, meter.clone(), cancel)
    }
}

impl SevenZipProvider {
    /// Open the archive that starts at byte `start` of the source: 0, or
    /// where it follows a program.
    fn open_at(
        &self,
        source: ProviderSource,
        start: u64,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        let meter = source.meter.clone();
        let (contents, session, _) =
            open_source(source, None, start, limits, cancel, password, progress)?;
        Self::opened(contents, session, limits, meter, cancel)
    }

    fn opened(
        mut contents: ArchiveContents,
        session: Session,
        limits: &ArchiveLimits,
        meter: ReadMeter,
        cancel: &CancellationToken,
    ) -> Result<OpenedArchive, ArchiveError> {
        list_targets(&session, &mut contents.entries, limits, meter, cancel)?;
        if let Some(reason) = session.edit_blocker() {
            contents
                .warnings
                .push(format!("Editing is turned off: {reason}."));
        }
        Ok(OpenedArchive {
            format: "7z".into(),
            metadata_revision: format!("{:x}", session.metadata.revision),
            contents,
            disabled: session.disabled(),
            session: Arc::new(session),
        })
    }
}

#[derive(Clone, Copy)]
enum Binding<'a> {
    Archive(&'a Path),
    Stage(&'a StagingZip<'a>),
    /// The parts of a new archive in the stage, read as one file.
    Parts(&'a Arc<dyn ReadSource>),
}

impl Binding<'_> {
    fn open(self) -> Result<File, ArchiveError> {
        match self {
            // Never waits on a FIFO or a device put at the path: anything
            // but a regular file there is a changed source.
            Self::Archive(path) => super::source::open_regular(path).map_err(|error| {
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidInput
                ) {
                    ArchiveError::SourceChanged
                } else {
                    error.into()
                }
            }),
            Self::Stage(stage) => stage.open_file(),
            Self::Parts(_) => Err(unsupported("one file of an archive in parts")),
        }
    }

    /// Whether `reader`, which `binding` opened, still reads what `stamp`
    /// and `identity` were taken of.
    fn unchanged(
        self,
        reader: &BudgetReader,
        stamp: &SourceStamp,
        identity: &Handle,
    ) -> Result<bool, ArchiveError> {
        if let Self::Parts(source) = self {
            return Ok(source.check_unchanged().is_ok());
        }
        Ok(SourceStamp::read(reader.one_file()?)? == *stamp && self.matches(identity))
    }

    fn matches(self, expected: &Handle) -> bool {
        self.open()
            .and_then(|file| Handle::from_file(file).map_err(Into::into))
            .is_ok_and(|handle| &handle == expected)
    }
}

/// Read the header of the archive that starts at byte `start` of the
/// source and build its listing. `progress` receives the header bytes
/// read, then the entries listed; cancellation is checked between reads
/// and between entries. `password` opens encrypted headers, and the session
/// keeps it for encrypted entries.
#[allow(clippy::too_many_arguments)] // The source, where the archive starts in it, and the open's terms.
fn open_source(
    source: ProviderSource,
    stage: Option<&StagingZip<'_>>,
    start: u64,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    password: Option<&ArchivePassword>,
    progress: &OpenProgressSink,
) -> Result<(ArchiveContents, Session, u64), ArchiveError> {
    let ProviderSource { path, file, meter } = source;
    let stamp = SourceStamp::read(&file)?;
    let identity = Handle::from_file(file.try_clone()?)?;
    let binding = stage.map_or(Binding::Archive(&path), Binding::Stage);
    // Every header read is added to the source's meter as it is made, so
    // a failed attempt is charged what it read.
    let window = stamp
        .size
        .checked_sub(start)
        .ok_or_else(|| invalid("the archive starts past the end of the file"))?;
    let reader = BudgetReader::windowed(
        file,
        SourceWindow::new(start, window)?,
        Some(meter),
        limits,
        cancel,
    );
    let source = OpenedSource {
        path: path.clone(),
        start,
        identity,
        stamp,
    };
    read_source(reader, source, binding, limits, password, progress)
}

/// Read the header of an archive from its parts, whose first one is `first`.
#[allow(clippy::too_many_arguments)] // The parts, and the open's terms.
fn open_parts(
    parts: &Arc<dyn ReadSource>,
    path: &Path,
    first: File,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    password: Option<&ArchivePassword>,
    meter: Option<ReadMeter>,
    progress: &OpenProgressSink,
) -> Result<(ArchiveContents, Session, u64), ArchiveError> {
    let source = OpenedSource {
        path: path.to_owned(),
        start: 0,
        identity: Handle::from_file(first)?,
        stamp: SourceStamp {
            size: parts.len(),
            modified: None,
        },
    };
    read_source(
        BudgetReader::over_source(Arc::clone(parts), meter, limits, cancel),
        source,
        Binding::Parts(parts),
        limits,
        password,
        progress,
    )
}

/// What a session remembers of the file it was opened from.
struct OpenedSource {
    path: PathBuf,
    start: u64,
    identity: Handle,
    stamp: SourceStamp,
}

fn read_source(
    mut reader: BudgetReader,
    source: OpenedSource,
    binding: Binding<'_>,
    limits: &ArchiveLimits,
    password: Option<&ArchivePassword>,
    progress: &OpenProgressSink,
) -> Result<(ArchiveContents, Session, u64), ArchiveError> {
    let OpenedSource {
        path,
        start,
        identity,
        stamp,
    } = source;
    let key = password.map(Password::new).transpose()?;
    let (archive, metadata, skipped) =
        read_header_with_progress(&mut reader, limits, key.as_ref(), progress)?;
    let entry_limit = limits.max_entries;
    if archive.files.len() as u64 > entry_limit {
        return Err(ArchiveError::LimitExceeded("7z entry count".into()));
    }
    let blocks = layout(&archive, metadata.data_end)?;
    let mut entries = Vec::with_capacity(archive.files.len());
    let mut uncompressed_size = 0_u64;
    let total = Some(archive.files.len() as u64);
    for (index, record) in archive.files.iter().enumerate() {
        reader.check()?;
        if index % 1024 == 0 {
            progress.report(OpenProgress::entries(
                OpenPhase::Listing,
                index as u64,
                total,
            ));
        }
        uncompressed_size = uncompressed_size
            .checked_add(record.size)
            .ok_or_else(|| invalid("total entry size overflows"))?;
        entries.push(entry_at(&path, &archive, &blocks, index, record));
    }
    progress.finish(OpenProgress::entries(
        OpenPhase::Listing,
        entries.len() as u64,
        total,
    ));
    if !binding.unchanged(&reader, &stamp, &identity)? {
        return Err(ArchiveError::SourceChanged);
    }
    let compressed_size = blocks.iter().map(|block| block.packed_size).sum();
    let encrypted_blocks = blocks.iter().any(BlockLayout::encrypted);
    // A password is kept when something needs it: the headers it opened,
    // or encrypted entries it may open.
    let kept = password
        .filter(|_| metadata.encrypted || encrypted_blocks)
        .map(ArchivePassword::share);
    Ok((
        ArchiveContents {
            entries,
            compressed_size,
            uncompressed_size,
            comment_hex: String::new(),
            warnings: Vec::new(),
        },
        Session {
            archive,
            skipped,
            blocks,
            path,
            set: None,
            start,
            identity,
            stamp,
            limits: limits.clone(),
            metadata,
            opened_read: reader.bytes_read(),
            encrypted_blocks,
            password: Mutex::new(kept),
            password_checked: AtomicBool::new(false),
        },
        reader.bytes_read(),
    ))
}

/// The text of a password. 7z derives its keys from it in UTF-16LE.
fn password_text(password: &ArchivePassword) -> Result<&str, ArchiveError> {
    std::str::from_utf8(password.expose())
        .map_err(|_| ArchiveError::Unsupported("a 7z password must be UTF-8 text".into()))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SourceStamp {
    size: u64,
    modified: Option<SystemTime>,
}

impl SourceStamp {
    fn read(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Header {
    revision: sha2::digest::Output<Sha256>,
    data_end: u64,
    /// The size of the next header as stored, encoded or not.
    size: u64,
    /// The size of the plain header, and what decoding it takes.
    plain: u64,
    decoder: u64,
    /// The header is encrypted, so the password opened it.
    encrypted: bool,
}

fn read_header(
    reader: &mut BudgetReader,
    limits: &ArchiveLimits,
    password: Option<&Password>,
) -> Result<(Archive, Header, Skipped), ArchiveError> {
    read_header_with_progress(reader, limits, password, &OpenProgressSink::default())
}

fn metadata_budget(limits: &ArchiveLimits) -> Option<u64> {
    let budget = limits
        .max_central_directory_bytes
        .min(limits.max_metadata_bytes);
    (budget != u64::MAX).then_some(budget)
}

/// What the header, raw and decoded, and its decoder may take under
/// `limits`. Limits without a metadata budget, as of an open the user
/// started, give it the memory it needs, as a payload decoder has. Limits
/// with one keep it within that budget and at most 2 MiB: background work
/// at that bound, or a user's own metadata limit.
pub(super) fn header_memory(limits: &ArchiveLimits) -> DecoderMemory {
    let Some(allowance) = metadata_budget(limits) else {
        return limits.decoder_memory;
    };
    let bytes = allowance.min(HEADER_MEMORY_KIB as u64 * 1024);
    match limits.decoder_memory {
        DecoderMemory::Background(limit) => DecoderMemory::Background(bytes.min(limit)),
        DecoderMemory::Allowed(limit) => DecoderMemory::Allowed(bytes.min(limit)),
        DecoderMemory::Available | DecoderMemory::Agreed(_) => DecoderMemory::Allowed(bytes),
    }
}

/// The most the parser takes for the header and what it makes of it, beyond
/// `header_memory`, under limits with a metadata budget: for each entry its
/// record, name, block and coders. An ordinary archive needs up to half of
/// it. A crafted header can declare more blocks than entries.
const PARSED_ENTRY_BYTES: u64 = 1024;

impl Header {
    /// Whether the header can be read under `limits`.
    fn check(&self, limits: &ArchiveLimits) -> Result<(), ArchiveError> {
        header_memory(limits).check(header_need(self.plain, self.decoder, limits))
    }
}

/// What a plain header of `size` bytes takes, with its decoder. The parser
/// then has a copy of its own. A metadata budget counts that copy with the
/// parsed records.
fn header_need(size: u64, decoder: u64, limits: &ArchiveLimits) -> u64 {
    let need = size.saturating_add(decoder);
    if metadata_budget(limits).is_some() {
        need
    } else {
        need.max(size.saturating_mul(2))
    }
}

/// How much the parser may take for a header of `size` bytes and its
/// records.
fn parser_memory(size: u64, limits: &ArchiveLimits) -> u64 {
    let allowance = header_memory(limits).allowance();
    if metadata_budget(limits).is_none() {
        return allowance;
    }
    // The names, in UTF-16 and then in UTF-8.
    let names = size.saturating_mul(3);
    let records = limits.max_entries.saturating_mul(PARSED_ENTRY_BYTES);
    allowance.saturating_add(names).saturating_add(records)
}

/// [`read_header`], reporting the header bytes read to `progress`. The
/// header is read without a password first; an encrypted one stops that
/// read at its AES coder, before anything is decrypted, and is read again
/// with `password`: none is `PasswordRequired`, and one it does not decode
/// with is `WrongPassword`. 7z keeps no check value for a password, so a
/// damaged encrypted header gives the same answer.
fn read_header_with_progress(
    reader: &mut BudgetReader,
    limits: &ArchiveLimits,
    password: Option<&Password>,
    progress: &OpenProgressSink,
) -> Result<(Archive, Header, Skipped), ArchiveError> {
    match header::read_once(reader, limits, None, progress) {
        Err(ArchiveError::PasswordRequired { .. }) => {}
        result => return result,
    }
    let Some(password) = password else {
        return Err(ArchiveError::PasswordRequired { entry_id: None });
    };
    header::read_once(reader, limits, Some(password), progress).map_err(|error| match error {
        error @ (ArchiveError::Cancelled
        | ArchiveError::LimitExceeded(_)
        | ArchiveError::MemoryNeeded { .. }
        | ArchiveError::SourceChanged
        | ArchiveError::Io(_)) => error,
        _ => ArchiveError::WrongPassword {
            entry_id: None,
            evidence: PasswordEvidence::Checksum,
        },
    })
}

/// [`header_error`], with the parser's refusal of a header or header
/// dictionary larger than its allowance named as the memory it needs, and
/// a packed header that does not match its CRC-32 named as damage, not as
/// a failed read.
fn header_memory_error(error: sevenz_rust2::Error, memory: DecoderMemory) -> ArchiveError {
    match error {
        sevenz_rust2::Error::MaxMemLimited { actaul_kb, .. } => {
            let needed = (actaul_kb as u64).saturating_mul(1024);
            ArchiveError::MemoryNeeded {
                needed,
                limit: memory.refusal(needed),
            }
        }
        sevenz_rust2::Error::Io(error, _)
            if error
                .get_ref()
                .and_then(|inner| inner.downcast_ref::<sevenz_rust2::Error>())
                .is_some_and(|inner| {
                    matches!(inner, sevenz_rust2::Error::ChecksumVerificationFailed)
                }) =>
        {
            invalid("header checksum mismatch")
        }
        error => header_error(error),
    }
}

fn header_error(error: sevenz_rust2::Error) -> ArchiveError {
    use sevenz_rust2::Error;
    match error {
        Error::Io(error, _)
            if error
                .get_ref()
                .is_some_and(|cause| cause.is::<sevenz_rust2::EncoderCancelled>()) =>
        {
            ArchiveError::Cancelled
        }
        Error::Io(error, _) => decoder_error(error),
        Error::MaxMemLimited { .. } => ArchiveError::LimitExceeded("7z header memory".into()),
        Error::PasswordRequired => ArchiveError::PasswordRequired { entry_id: None },
        error @ (Error::UnsupportedCompressionMethod(_)
        | Error::UnsupportedVersion { .. }
        | Error::ExternalUnsupported
        | Error::Unsupported(_)) => unsupported(&error.to_string()),
        error => invalid(&error.to_string()),
    }
}

fn decoder_error(error: io::Error) -> ArchiveError {
    if super::refused_by_decoder(&error) {
        invalid(&error.to_string())
    } else {
        error.into()
    }
}

fn invalid(reason: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("7z: {reason}"))
}

fn unsupported(reason: &str) -> ArchiveError {
    ArchiveError::Unsupported(format!("7z: {reason}"))
}

fn u32_field(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes.try_into().expect("fixed 7z field"))
}

/// The window an LZMA or LZMA2 decoder of `size` bytes is given: the
/// dictionary, cut to the size where that is smaller. Every match lies in
/// the data decoded so far, so the cut changes nothing for valid data, and
/// the window, which grows with the output, stays within it.
fn window(dictionary: u32, size: u64) -> u32 {
    u32::try_from(size.max(4096)).map_or(dictionary, |size| dictionary.min(size))
}

fn u64_field(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(bytes.try_into().expect("fixed 7z field"))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Method {
    Stored,
    Lzma { dictionary: u32, properties: u8 },
    Lzma2 { dictionary: u32 },
    Bzip2,
    Deflate,
}

impl Method {
    fn of(coder: &Coder) -> Result<Self, ArchiveError> {
        let method = match (coder.encoder_method_id(), coder.properties()) {
            (EncoderMethod::ID_COPY, []) => Self::Stored,
            (EncoderMethod::ID_LZMA, [properties, size @ ..]) if size.len() == 4 => {
                let size = u32_field(size);
                Self::Lzma {
                    dictionary: size,
                    properties: *properties,
                }
            }
            (EncoderMethod::ID_LZMA2, [property @ 0..=39]) => {
                let property = u32::from(*property);
                let size = (2 | (property & 1)) << (property / 2 + 11);
                Self::Lzma2 { dictionary: size }
            }
            // 4 GiB less one byte, the largest LZMA2 dictionary.
            (EncoderMethod::ID_LZMA2, [40]) => Self::Lzma2 {
                dictionary: u32::MAX,
            },
            (EncoderMethod::ID_BZIP2, []) => Self::Bzip2,
            (EncoderMethod::ID_DEFLATE, []) => Self::Deflate,
            (
                EncoderMethod::ID_LZMA
                | EncoderMethod::ID_LZMA2
                | EncoderMethod::ID_COPY
                | EncoderMethod::ID_BZIP2
                | EncoderMethod::ID_DEFLATE,
                _,
            ) => {
                return Err(invalid("invalid compression properties"));
            }
            (id, _) => {
                return Err(unsupported(&format!(
                    "the {} compression method",
                    method_name(id)
                )));
            }
        };
        Ok(method)
    }

    /// The memory decoding `size` bytes takes: the dictionary, or the
    /// size where that is smaller, as a window holds no more than the
    /// data decoded so far and the decoder is given no larger a one, and
    /// the decoder's state: its literal probabilities, 0x300 of two bytes
    /// for each literal state, and 40 KiB besides, as lzma-rust2 counts
    /// it for LZMA2.
    fn memory(self, size: u64) -> u64 {
        const STATE: u64 = 40 * 1024;
        let literals = |lc_lp: u8| (0x300_u64 * 2) << lc_lp.min(12);
        match self {
            Self::Stored => 0,
            Self::Lzma {
                dictionary,
                properties,
            } => {
                let lc_lp = properties % 9 + (properties / 9) % 5;
                u64::from(window(dictionary, size)) + literals(lc_lp) + STATE
            }
            // LZMA2 keeps lc + lp at most 4.
            Self::Lzma2 { dictionary } => u64::from(window(dictionary, size)) + literals(4) + STATE,
            // A block of up to 900,000 bytes, kept as four bytes for each,
            // and the decoder's tables, as libbzip2 counts it (3,700 KiB).
            Self::Bzip2 => 3_700 * 1024,
            // The 32 KiB window and the decoder's state.
            Self::Deflate => 64 * 1024,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Stored => "stored",
            Self::Lzma { .. } => "lzma",
            Self::Lzma2 { .. } => "lzma2",
            Self::Bzip2 => "bzip2",
            Self::Deflate => "deflate",
        }
    }
}

/// The name 7-Zip gives a coder's method, for a refusal; the ID in hex for
/// one it does not know.
fn method_name(id: &[u8]) -> String {
    const NAMES: &[(&[u8], &str)] = &[
        (EncoderMethod::ID_PPMD, "PPMd"),
        (EncoderMethod::ID_DEFLATE64, "Deflate64"),
        (EncoderMethod::ID_BCJ2, "BCJ2"),
        (EncoderMethod::ID_ZSTD, "Zstandard"),
        (EncoderMethod::ID_BROTLI, "Brotli"),
        (EncoderMethod::ID_LZ4, "LZ4"),
        (EncoderMethod::ID_LZS, "LZ5"),
        (EncoderMethod::ID_LIZARD, "Lizard"),
        (EncoderMethod::ID_AES256_SHA256, "7zAES"),
        (EncoderMethod::ID_COPY, "Copy"),
        (EncoderMethod::ID_LZMA, "LZMA"),
        (EncoderMethod::ID_LZMA2, "LZMA2"),
        (EncoderMethod::ID_BZIP2, "BZip2"),
        (EncoderMethod::ID_DEFLATE, "Deflate"),
    ];
    NAMES.iter().find(|(known, _)| *known == id).map_or_else(
        || {
            let hex: String = id.iter().map(|byte| format!("{byte:02X}")).collect();
            format!("unknown ({hex})")
        },
        |(_, name)| (*name).to_owned(),
    )
}

/// A length-preserving filter after the compression method. The BCJ
/// filters use the default starting offset, the only one 7-Zip writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Filter {
    X86,
    Arm,
    ArmThumb,
    Arm64,
    PowerPc,
    Sparc,
    Ia64,
    RiscV,
    Delta { distance: u16 },
}

impl Filter {
    fn of(coder: &Coder) -> Result<Self, ArchiveError> {
        let bcj = match coder.encoder_method_id() {
            EncoderMethod::ID_BCJ_X86 => Some(Self::X86),
            EncoderMethod::ID_BCJ_ARM => Some(Self::Arm),
            EncoderMethod::ID_BCJ_ARM_THUMB => Some(Self::ArmThumb),
            EncoderMethod::ID_BCJ_ARM64 => Some(Self::Arm64),
            EncoderMethod::ID_BCJ_PPC => Some(Self::PowerPc),
            EncoderMethod::ID_BCJ_SPARC => Some(Self::Sparc),
            EncoderMethod::ID_BCJ_IA64 => Some(Self::Ia64),
            EncoderMethod::ID_BCJ_RISCV => Some(Self::RiscV),
            _ => None,
        };
        match (bcj, coder.encoder_method_id(), coder.properties()) {
            (Some(filter), _, []) => Ok(filter),
            // A starting offset other than 0, which 7-Zip does not write.
            (Some(filter), _, _) => {
                Err(unsupported(&format!("{} filter properties", filter.name())))
            }
            (None, EncoderMethod::ID_DELTA, [distance]) => Ok(Self::Delta {
                distance: u16::from(*distance) + 1,
            }),
            (None, EncoderMethod::ID_DELTA, _) => Err(invalid("invalid Delta filter properties")),
            (None, id, _) => Err(unsupported(&format!(
                "the {} filter or method after the compression method",
                method_name(id)
            ))),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::X86 => "BCJ x86",
            Self::Arm => "BCJ ARM",
            Self::ArmThumb => "BCJ ARM Thumb",
            Self::Arm64 => "BCJ ARM64",
            Self::PowerPc => "BCJ PowerPC",
            Self::Sparc => "BCJ SPARC",
            Self::Ia64 => "BCJ IA-64",
            Self::RiscV => "BCJ RISC-V",
            Self::Delta { .. } => "Delta",
        }
    }

    fn is_bcj(self) -> bool {
        !matches!(self, Self::Delta { .. })
    }
}

/// The AES-256 layer of an encrypted block: the coder's properties, which
/// hold the salt, the IV and the key derivation's work, and the size of the
/// data it decrypts, the compressed stream without its padding.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Encryption {
    properties: Vec<u8>,
    size: u64,
}

#[derive(Clone, Debug)]
struct BlockDecoderSpec {
    encryption: Option<Encryption>,
    method: Method,
    filter: Option<Filter>,
}

impl BlockDecoderSpec {
    // Called only for a block with one packed stream. The parser requires one
    // output per coder and unique bind pairs. Follow that graph rather than
    // assuming the on-disk coder list is in decoding order: from the packed
    // stream, an optional AES-256 layer, the method, and an optional filter.
    fn of(block: &Block, packed_size: u64) -> Result<Self, ArchiveError> {
        let count = block.coders.len();
        if block.coders.iter().any(|coder| coder.num_in_streams() != 1) {
            return Err(invalid(
                "compression and filter coders must have one input stream",
            ));
        }
        let chain: Vec<(usize, &Coder)> = block.ordered_coder_iter().collect();
        if chain.len() != count {
            return Err(invalid("disconnected compression filter chain"));
        }
        let mut chain = chain.into_iter().peekable();
        let encryption = match chain
            .next_if(|(_, coder)| coder.encoder_method_id() == EncoderMethod::ID_AES256_SHA256)
        {
            Some((index, coder)) => {
                let size = block.get_unpack_size_at_index(index);
                // AES works in blocks of 16 bytes, so the packed stream is
                // the decrypted data padded to the next multiple of 16.
                if !packed_size.is_multiple_of(16) || size > packed_size || packed_size - size >= 16
                {
                    return Err(invalid("encrypted block sizes do not match"));
                }
                Some(Encryption {
                    properties: coder.properties().to_vec(),
                    size,
                })
            }
            None => None,
        };
        let method = match chain.next() {
            Some((_, coder)) => Method::of(coder)?,
            // Some writers encrypt a header without packing it, and leave
            // the Copy coder out.
            None if encryption.is_some() => Method::Stored,
            None => return Err(invalid("missing packed coder")),
        };
        let filter = chain
            .next()
            .map(|(_, coder)| Filter::of(coder))
            .transpose()?;
        if chain.next().is_some() {
            return Err(unsupported("more than one filter in a compression block"));
        }
        Ok(Self {
            encryption,
            method,
            filter,
        })
    }

    /// The index of the coder whose output is not decoded data: the AES
    /// layer's, which is the compressed stream.
    fn encrypted_index(block: &Block) -> Option<usize> {
        block
            .coders
            .iter()
            .position(|coder| coder.encoder_method_id() == EncoderMethod::ID_AES256_SHA256)
    }
}

#[derive(Debug)]
struct BlockLayout {
    first_entry: usize,
    end_entry: usize,
    start: u64,
    packed_size: u64,
    size: u64,
    decoder: Result<BlockDecoderSpec, ArchiveError>,
    crc: Option<u32>,
    /// An AES-256 coder encrypts the block's data.
    encrypted: bool,
}

impl BlockLayout {
    fn encrypted(&self) -> bool {
        self.encrypted
    }
}

fn layout(archive: &Archive, data_end: u64) -> Result<Vec<BlockLayout>, ArchiveError> {
    let base = HEADER_BYTES
        .checked_add(archive.pack_pos())
        .ok_or_else(|| invalid("packed stream offset overflows"))?;
    let map = &archive.stream_map;
    let starts = map.block_first_pack_stream_index();
    let offsets = map.pack_stream_offsets();
    let sizes = archive.pack_sizes();
    if starts.len() != archive.blocks.len()
        || map.block_first_file_index.len() != archive.blocks.len()
        || map.file_block_index.len() != archive.files.len()
        || offsets.len() != sizes.len()
        || (starts.is_empty() && !sizes.is_empty())
    {
        return Err(invalid("incomplete compression block mapping"));
    }
    let mut end_entries = map.block_first_file_index.clone();
    for (index, record) in archive.files.iter().enumerate() {
        if let Some(block) = map.file_block_index[index] {
            let end = end_entries
                .get_mut(block)
                .ok_or_else(|| invalid("entry refers to an unknown compression block"))?;
            if record.has_stream {
                *end = index + 1;
            }
        } else if record.has_stream {
            return Err(invalid("entry has no compression block"));
        }
    }
    if let Some((&offset, &size)) = offsets.last().zip(sizes.last()) {
        base.checked_add(offset)
            .and_then(|offset| offset.checked_add(size))
            .filter(|&end| end <= data_end)
            .ok_or_else(|| invalid("packed streams extend into the next header"))?;
    }
    archive
        .blocks
        .iter()
        .enumerate()
        .map(|(index, block)| {
            let first = starts[index];
            let end = starts.get(index + 1).copied().unwrap_or(sizes.len());
            let packed = sizes
                .get(first..end)
                .ok_or_else(|| invalid("compression block has an invalid packed stream range"))?;
            let packed_size = packed.iter().sum();
            let first_entry = map.block_first_file_index[index];
            let end_entry = end_entries[index];
            let files = archive
                .files
                .get(first_entry..end_entry)
                .ok_or_else(|| invalid("compression block has an invalid entry range"))?;
            if files.is_empty() && !packed.is_empty() {
                return Err(invalid("packed data has no corresponding entries"));
            }
            let size = files
                .iter()
                .try_fold(0_u64, |total, file| total.checked_add(file.size))
                .ok_or_else(|| invalid("block entry sizes overflow"))?;
            let decoder = if packed.len() == 1 {
                BlockDecoderSpec::of(block, packed_size)
            } else {
                Err(multi_stream(block))
            };
            // Every coder but AES puts out the block's data: the method
            // and a length-preserving filter. AES alone does too.
            let encrypted_index = BlockDecoderSpec::encrypted_index(block);
            if decoder.is_ok()
                && (0..block.coders.len())
                    .filter(|&index| Some(index) != encrypted_index || block.coders.len() == 1)
                    .any(|index| size != block.get_unpack_size_at_index(index))
            {
                return Err(invalid("entry sizes do not fill their compression block"));
            }
            Ok(BlockLayout {
                first_entry,
                end_entry,
                start: base + offsets.get(first).copied().unwrap_or(0),
                packed_size,
                size,
                decoder,
                crc: block.has_crc.then_some(block.crc as u32),
                encrypted: encrypted_index.is_some(),
            })
        })
        .collect()
}

/// Why a block of more than one packed stream is not read: BCJ2, which
/// splits x86 code into four streams, by name.
fn multi_stream(block: &Block) -> ArchiveError {
    if block
        .coders
        .iter()
        .any(|coder| coder.encoder_method_id() == EncoderMethod::ID_BCJ2)
    {
        unsupported("the BCJ2 filter, which splits a block into four streams")
    } else {
        unsupported("multi-stream blocks")
    }
}

/// The Unix mode that p7zip, 7-Zip and bsdtar keep above the attributes of
/// Windows, with the bit that says so.
fn unix_mode(record: &SevenZipEntry) -> Option<u32> {
    const UNIX_EXTENSION: u32 = 0x8000;
    let attributes = record.windows_attributes;
    (record.has_windows_attributes && attributes & UNIX_EXTENSION != 0).then_some(attributes >> 16)
}

fn kind(record: &SevenZipEntry) -> EntryKind {
    let mode = record.windows_attributes >> 16;
    let from_input = super::data_of_input(mode, record.size);
    // p7zip and 7-Zip extend Windows attributes with Unix mode in the high
    // word. The data of a Windows reparse point is not text, so that is no
    // link here.
    if record.is_anti_item
        || (record.has_windows_attributes && record.windows_attributes & 0x400 != 0)
    {
        EntryKind::Special
    } else if unix_mode(record).is_some_and(|mode| mode & 0o170_000 == 0o120_000)
        && record.has_stream
        && !record.is_directory
    {
        EntryKind::Symlink
    } else if record.has_windows_attributes
        && !(from_input || matches!(mode & 0o170_000, 0 | 0o100_000 | 0o040_000))
    {
        EntryKind::Special
    } else if record.is_directory {
        EntryKind::Directory
    } else {
        EntryKind::File
    }
}

fn entry_at(
    path: &Path,
    archive: &Archive,
    blocks: &[BlockLayout],
    index: usize,
    record: &SevenZipEntry,
) -> ArchiveEntry {
    let block = archive.stream_map.file_block_index[index].map(|index| &blocks[index]);
    let kind = kind(record);
    let is_directory = kind == EntryKind::Directory;
    let mut display = record.name.clone();
    if is_directory && !display.ends_with('/') {
        display.push('/');
    }
    if display.is_empty() && kind == EntryKind::File {
        display = super::stream::unnamed_file(path);
    }
    let mut name_hex = String::new();
    for unit in record.name.encode_utf16() {
        for byte in unit.to_le_bytes() {
            let _ = write!(name_hex, "{byte:02x}");
        }
    }
    let utc_seconds = record
        .has_last_modified_date
        .then(|| (u64::from(record.last_modified_date) / 10_000_000) as i64 - 11_644_473_600);
    let packed_size = if record.has_stream {
        block
            .filter(|block| block.first_entry == index && block.end_entry == index + 1)
            .map(|block| block.packed_size)
    } else {
        Some(0)
    };
    let mut name = NameResolution {
        display,
        encoding: None,
        provenance: NameProvenance::SourceName,
        state: NameState::Resolved,
        diagnostics: Vec::new(),
        candidates: Vec::new(),
        selected_candidate: None,
    };
    name.leave_out_current_folder();
    ArchiveEntry {
        id: index as EntryId,
        name,
        raw_name_hex: name_hex,
        raw_extra_hex: String::new(),
        raw_comment_hex: String::new(),
        flags: 0,
        raw_local_name_hex: String::new(),
        raw_local_extra_hex: String::new(),
        local_flags: 0,
        compressed_size: packed_size.unwrap_or(0),
        size: record.size,
        compression_method: 0,
        crc32: record.crc as u32,
        kind,
        unix_mode: unix_mode(record),
        posix_permissions: None,
        is_directory,
        encrypted: archive.is_file_encrypted(index),
        local_header_offset: 0,
        modified: utc_seconds
            .and_then(|time| jiff::Timestamp::from_second(time).ok())
            .map(|time| time.strftime("%Y-%m-%d %H:%M:%S").to_string()),
        modified_time: ModifiedTime {
            utc_seconds,
            dos_seconds: None,
        },
        warnings: Vec::new(),
        container: EntryFacts {
            size: Some(record.size),
            packed_size,
            checksums: record
                .has_crc
                .then(|| EntryChecksum::crc32(record.crc as u32))
                .into_iter()
                .collect(),
            codec: block
                .and_then(|block| block.decoder.as_ref().ok())
                .map(|decoder| decoder.method.name().to_owned()),
        },
        // Its data is the target, as 7-Zip and bsdtar store a link of Unix.
        link: (kind == EntryKind::Symlink).then_some(EntryLink::Symbolic {
            target: None,
            directory: None,
            junction: false,
        }),
    }
}

/// How much is decoded to show the targets of the links in a list. The others
/// are read when they are extracted.
const LISTED_TARGET_BYTES: u64 = 1 << 20;

/// Add the targets of the links to `entries` where little has to be decoded
/// for them. One that cannot be read stays unknown here, and an extraction
/// says why.
fn list_targets(
    session: &Session,
    entries: &mut [ArchiveEntry],
    limits: &ArchiveLimits,
    meter: ReadMeter,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    let mut left = LISTED_TARGET_BYTES;
    let mut wanted = Vec::new();
    let has_password = session.password().is_some();
    // The last one of a block says how much of it is decoded.
    let mut last: Option<(usize, u64)> = None;
    for (index, entry) in entries.iter().enumerate() {
        if entry.kind != EntryKind::Symlink {
            continue;
        }
        let Some(block) = session.archive.stream_map.file_block_index[index] else {
            continue;
        };
        let layout = &session.blocks[block];
        let end = session
            .prefix_bytes(layout, index)
            .saturating_add(entry.size);
        let decoded = match last {
            Some((earlier, bytes)) if earlier == block => bytes,
            _ => 0,
        };
        let Some(rest) = left.checked_sub(end - decoded) else {
            continue;
        };
        if layout.decoder.is_err() || (layout.encrypted && !has_password) {
            continue;
        }
        left = rest;
        last = Some((block, end));
        wanted.push(index);
    }
    if wanted.is_empty() {
        return Ok(());
    }
    let stream_limits = StreamLimits {
        max_total_bytes: LISTED_TARGET_BYTES,
        max_read_bytes: limits.max_read_bytes,
        operation_timeout: limits.operation_timeout,
        decoder_memory: limits.decoder_memory,
        ..StreamLimits::default()
    };
    let binding = session.binding();
    let Ok(mut stream) = session.stream_for(binding, &stream_limits, Some(meter), cancel) else {
        return cancel.check();
    };
    for index in wanted {
        let mut target = Vec::new();
        let read = stream.verify_entry(index as EntryId, &mut target, &mut |_| {});
        if read.is_err() {
            return cancel.check();
        }
        if let Some(EntryLink::Symbolic { target: shown, .. }) = &mut entries[index].link {
            *shown = String::from_utf8(target).ok();
        }
    }
    Ok(())
}

#[derive(Debug)]
struct Session {
    archive: Archive,
    /// The header's records that a save would lose.
    skipped: Skipped,
    blocks: Vec<BlockLayout>,
    path: PathBuf,
    /// The files that hold the archive, read where they are. `path` is the
    /// one of them that was opened.
    set: Option<Arc<dyn ReadSource>>,
    /// Where the archive starts in its file: after the program of a
    /// self-extracting archive, else 0. Every offset of the archive counts
    /// from it.
    start: u64,
    identity: Handle,
    stamp: SourceStamp,
    limits: ArchiveLimits,
    metadata: Header,
    /// Bytes of the file the open read: the header a preview reads again,
    /// and what a script's read limit is charged for the open.
    opened_read: u64,
    /// An AES-256 coder encrypts at least one block.
    encrypted_blocks: bool,
    /// The password for encrypted headers or entries, when one was given.
    password: Mutex<Option<ArchivePassword>>,
    /// An encrypted block decoded with the password and matched its CRC.
    password_checked: AtomicBool,
}

impl Session {
    /// What the session reads.
    fn binding(&self) -> Binding<'_> {
        match &self.set {
            Some(set) => Binding::Parts(set),
            None => Binding::Archive(&self.path),
        }
    }

    /// The password the session keeps, if any.
    fn password(&self) -> Option<ArchivePassword> {
        self.password
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(ArchivePassword::share)
    }

    /// The key text for the encrypted headers, which every recheck of the
    /// header needs.
    fn header_key(&self) -> Result<Option<Password>, ArchiveError> {
        if !self.metadata.encrypted {
            return Ok(None);
        }
        let password = self
            .password()
            .ok_or(ArchiveError::PasswordRequired { entry_id: None })?;
        Password::new(&password).map(Some)
    }

    /// Note that a decoded encrypted block matched its CRC, which proves the
    /// password.
    fn password_proven(&self) {
        self.password_checked.store(true, Ordering::Relaxed);
    }

    /// Whether the password is right: an encrypted block matched its CRC
    /// with it, or the header decoded with it and matched its own. 7-Zip
    /// encrypts the header and the files with the one password.
    fn password_fits(&self) -> bool {
        self.password_checked.load(Ordering::Relaxed) || self.metadata.encrypted
    }

    /// Whether rechecking the header, as each preview does, keeps to the
    /// entry count and the header allowance of `limits`: what an open under
    /// them would accept.
    fn recheck_within(&self, limits: &ArchiveLimits) -> bool {
        self.archive.files.len() as u64 <= limits.max_entries && self.metadata.check(limits).is_ok()
    }

    fn entry(&self, id: EntryId) -> Result<(usize, &SevenZipEntry), ArchiveError> {
        let index = usize::try_from(id).map_err(|_| ArchiveError::EntryNotFound(id))?;
        self.archive
            .files
            .get(index)
            .map(|file| (index, file))
            .ok_or(ArchiveError::EntryNotFound(id))
    }

    fn verify(
        &self,
        reader: &mut BudgetReader,
        binding: Binding<'_>,
        limits: &ArchiveLimits,
    ) -> Result<(), ArchiveError> {
        let unchanged =
            |reader: &BudgetReader| binding.unchanged(reader, &self.stamp, &self.identity);
        if !unchanged(reader)? {
            return Err(ArchiveError::SourceChanged);
        }
        let key = self.header_key()?;
        match read_header(reader, limits, key.as_ref()) {
            Ok((_, header, _)) if header == self.metadata && unchanged(reader)? => Ok(()),
            Err(
                error @ (ArchiveError::Cancelled
                | ArchiveError::LimitExceeded(_)
                | ArchiveError::MemoryNeeded { .. }
                | ArchiveError::Io(_)),
            ) => Err(error),
            _ => Err(ArchiveError::SourceChanged),
        }
    }
}
