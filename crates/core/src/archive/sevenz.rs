//! The in-process 7z reader. Metadata comes from sevenz-rust2; entry I/O
//! uses one bounded decoder cursor so consecutive solid members cost one pass.

mod create;
mod options;
mod program;
mod rewrite;
mod sfx;
mod stream;

pub(super) use create::{check_creation, create_archive, create_guarded, new_destination};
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
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use same_file::Handle;
use sevenz_rust2::{Archive, ArchiveEntry as SevenZipEntry, Block, Coder, EncoderMethod, Password};
use sha2::{Digest, Sha256};

use super::provider::{BudgetReader, StagingZip};
use super::registry::{ArchivePlacement, ProgramArchive, ProgramSearch};
use super::source::{SidecarAccess, SourceWindow};
use super::{
    ArchiveCapability, ArchiveContents, ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword,
    ArchiveProvider, CancellationToken, DecoderMemory, EntryChecksum, EntryFacts, EntryId,
    EntryKind, FilenamePolicy, FormatCapabilities, MetadataAction, MetadataField,
    MetadataOperation, MetadataPolicy, MetadataRule, MetadataRuleGroup, MetadataScope,
    ModifiedTime, NameProvenance, NameResolution, NameState, OpenPhase, OpenProgress,
    OpenProgressSink, OpenedArchive, PasswordEvidence, ProviderDescriptor, ProviderSource,
};

pub(super) const PROVIDER: &str = "sevenz-rust2";
pub(super) const VERSION: &str = "0.27.0";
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

    /// A self-extracting 7z is a Windows program with the archive after
    /// its image (#120).
    fn recognizes_after_program(&self, prefix: &[u8]) -> bool {
        prefix.starts_with(b"MZ")
    }

    /// The same search [`Self::open_after_program`] makes, for detection:
    /// the program's headers, then at most 64 KiB after its image, and the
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
        let (mut contents, session, _) =
            open_source(source, None, start, limits, cancel, password, progress)?;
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
        }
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
    // Every header read is added to the source's meter as it is made, so
    // a failed attempt is charged what it read.
    let window = stamp
        .size
        .checked_sub(start)
        .ok_or_else(|| invalid("the archive starts past the end of the file"))?;
    let mut reader = BudgetReader::windowed(
        file,
        SourceWindow::new(start, window)?,
        Some(meter),
        limits,
        cancel,
    );
    let key = password.map(header_password).transpose()?;
    let (archive, metadata) =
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
        entries.push(entry_at(&archive, &blocks, index, record));
    }
    progress.finish(OpenProgress::entries(
        OpenPhase::Listing,
        entries.len() as u64,
        total,
    ));
    let binding = stage.map_or(Binding::Archive(&path), Binding::Stage);
    if SourceStamp::read(reader.one_file()?)? != stamp || !binding.matches(&identity) {
        return Err(ArchiveError::SourceChanged);
    }
    let compressed_size = blocks.iter().map(|block| block.packed_size).sum();
    // The decoded header holds at least every name in UTF-16 with its
    // terminator, and at least what is stored when it is not encoded.
    let names = archive.files.iter().fold(0_u64, |total, file| {
        total.saturating_add(2 * (file.name.encode_utf16().count() as u64 + 1))
    });
    let header_bytes = names.max(metadata.size);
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
            blocks,
            path,
            start,
            identity,
            stamp,
            limits: limits.clone(),
            metadata,
            header_bytes,
            opened_read: reader.bytes_read(),
            encrypted_blocks,
            password: Mutex::new(kept),
            password_checked: AtomicBool::new(false),
        },
        reader.bytes_read(),
    ))
}

/// The password as 7z derives its keys from it: the text in UTF-16LE.
fn header_password(password: &ArchivePassword) -> Result<Password, ArchiveError> {
    std::str::from_utf8(password.expose())
        .map(Password::new)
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
    /// The header is encrypted, so the password opened it.
    encrypted: bool,
}

/// Hash the actual bytes consumed by metadata parsing, including the packed
/// header when the writer stored it away from the final header descriptor.
struct HeaderReader<'a> {
    input: &'a mut BudgetReader,
    digest: Sha256,
    position: u64,
    signature: &'a [u8; HEADER_BYTES as usize],
    /// Header bytes read so far, for the open's progress.
    consumed: u64,
    progress: &'a OpenProgressSink,
    /// The header's reads in all, as far as they are known: the start
    /// header and the next header, then the packed header an encoded one
    /// names, once its descriptor is read.
    total: Option<u64>,
    /// The first bytes of the next header, kept as they are read until an
    /// encoded header's packed size can be known from them.
    descriptor: Descriptor,
}

/// Where the next header is and what of it has been read.
struct Descriptor {
    start: u64,
    size: u64,
    bytes: Vec<u8>,
    resolved: bool,
}

impl Descriptor {
    /// The most of the next header that is kept to find a packed size.
    const KEPT: u64 = 64;

    fn new(start: u64, size: u64) -> Self {
        Self {
            start,
            size,
            bytes: Vec::new(),
            resolved: size == 0,
        }
    }

    /// Keep what of `read`, read at `position`, belongs to the next
    /// header's first bytes. Once they are all kept, the bytes an encoded
    /// header adds to the reads: `Some(0)` for a plain header, `None` when
    /// they cannot be told.
    fn add(&mut self, position: u64, read: &[u8]) -> Option<Option<u64>> {
        if self.resolved {
            return None;
        }
        let wanted = self.size.min(Self::KEPT);
        let from = self.start + self.bytes.len() as u64;
        let end = position + read.len() as u64;
        if position <= from && from < end {
            let take = (end - from).min(wanted - self.bytes.len() as u64);
            let at = (from - position) as usize;
            self.bytes.extend_from_slice(&read[at..at + take as usize]);
        }
        if (self.bytes.len() as u64) < wanted {
            return None;
        }
        self.resolved = true;
        Some(encoded_packed_size(&self.bytes))
    }
}

/// The packed bytes an encoded header's descriptor names, from its first
/// bytes: 0 when the header is not encoded, `None` when its pack streams
/// do not fit in what is kept.
fn encoded_packed_size(descriptor: &[u8]) -> Option<u64> {
    let Some(rest) = descriptor.strip_prefix(&[0x17]) else {
        return Some(0);
    };
    // PackInfo: the streams' offset, their count, then each one's size.
    let rest = rest.strip_prefix(&[0x06])?;
    let (_, rest) = header_uint(rest)?;
    let (count, rest) = header_uint(rest)?;
    let mut rest = rest.strip_prefix(&[0x09])?;
    let mut packed = 0_u64;
    for _ in 0..count {
        let (size, tail) = header_uint(rest)?;
        packed = packed.checked_add(size)?;
        rest = tail;
    }
    Some(packed)
}

impl Read for HeaderReader<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let n = self.input.read(output)?;
        self.consumed += n as u64;
        if let Some(packed) = self.descriptor.add(self.position, &output[..n]) {
            self.total = self
                .total
                .zip(packed)
                .and_then(|(total, packed)| total.checked_add(packed));
        }
        self.progress.report(OpenProgress::bytes(
            OpenPhase::Reading,
            self.consumed,
            self.total,
        ));
        if self.position < HEADER_BYTES {
            let start = self.position as usize;
            let len = n.min(self.signature.len() - start);
            if output[..len] != self.signature[start..start + len] {
                return Err(io::Error::other(ArchiveError::SourceChanged));
            }
        }
        self.position += n as u64;
        self.digest.update(&output[..n]);
        Ok(n)
    }
}

impl Seek for HeaderReader<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let offset = self.input.seek(position)?;
        self.position = offset;
        self.digest.update(offset.to_le_bytes());
        Ok(offset)
    }
}

fn read_header(
    reader: &mut BudgetReader,
    limits: &ArchiveLimits,
    password: Option<&Password>,
) -> Result<(Archive, Header), ArchiveError> {
    read_header_with_progress(reader, limits, password, &OpenProgressSink::default())
}

/// What the header, raw and decoded, and its decoder may take under
/// `limits`. Limits without a metadata budget, as of an open the user
/// started, give it the memory it needs, as a payload decoder has. Limits
/// with one keep it within that budget and at most 2 MiB: background work
/// at that bound, or a user's own metadata limit.
pub(super) fn header_memory(limits: &ArchiveLimits) -> DecoderMemory {
    let allowance = limits
        .max_central_directory_bytes
        .min(limits.max_metadata_bytes);
    if allowance == u64::MAX {
        return limits.decoder_memory;
    }
    let bytes = allowance.min(HEADER_MEMORY_KIB as u64 * 1024);
    match limits.decoder_memory {
        DecoderMemory::Background(limit) => DecoderMemory::Background(bytes.min(limit)),
        DecoderMemory::Allowed(limit) => DecoderMemory::Allowed(bytes.min(limit)),
        DecoderMemory::Available | DecoderMemory::Agreed(_) => DecoderMemory::Allowed(bytes),
    }
}

/// [`header_memory`] in whole KiB, as the parser takes it.
fn header_memory_kib(memory: DecoderMemory) -> usize {
    usize::try_from(memory.allowance() / 1024).unwrap_or(usize::MAX)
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
) -> Result<(Archive, Header), ArchiveError> {
    match read_header_once(reader, limits, None, progress) {
        Err(ArchiveError::PasswordRequired { .. }) => {}
        result => return result,
    }
    let Some(password) = password else {
        return Err(ArchiveError::PasswordRequired { entry_id: None });
    };
    read_header_once(reader, limits, Some(password), progress).map_err(|error| match error {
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

/// One read of the header, with `password` for an encrypted one.
fn read_header_once(
    reader: &mut BudgetReader,
    limits: &ArchiveLimits,
    password: Option<&Password>,
    progress: &OpenProgressSink,
) -> Result<(Archive, Header), ArchiveError> {
    let source_len = reader.seek(SeekFrom::End(0))?;
    reader.rewind()?;
    let mut signature = [0; HEADER_BYTES as usize];
    reader.read_exact(&mut signature)?;
    if !SevenZipProvider.recognizes(&signature) {
        return Err(invalid("missing the 7z signature"));
    }
    if signature[6] != 0 {
        return Err(unsupported("major version"));
    }
    if crc32fast::hash(&signature[12..]) != u32_field(&signature[8..12]) {
        return Err(invalid("start header checksum mismatch"));
    }
    let data_end = HEADER_BYTES
        .checked_add(u64_field(&signature[12..20]))
        .ok_or_else(|| invalid("next header offset overflows"))?;
    let header_size = u64_field(&signature[20..28]);
    data_end
        .checked_add(header_size)
        .filter(|&end| end <= source_len)
        .ok_or_else(|| invalid("next header lies outside the source file"))?;
    let memory = header_memory(limits);
    memory.check(header_size)?;
    let memory_kib = header_memory_kib(memory);
    let position = reader.seek(SeekFrom::Start(0))?;
    let mut hashed = HeaderReader {
        input: reader,
        digest: Sha256::new(),
        position,
        signature: &signature,
        consumed: 0,
        progress,
        total: HEADER_BYTES.checked_add(header_size),
        descriptor: Descriptor::new(data_end, header_size),
    };
    hashed.digest.update(source_len.to_le_bytes());
    hashed.digest.update(signature);
    hashed.digest.update([u8::from(password.is_some())]);
    // A reference empty 7z has no next header. There is nothing to parse.
    let archive = if header_size == 0 {
        if data_end != HEADER_BYTES || u32_field(&signature[28..32]) != 0 {
            return Err(invalid("inconsistent empty next header"));
        }
        Archive::default()
    } else {
        let empty = Password::empty();
        Archive::read_with_memory_limit(&mut hashed, password.unwrap_or(&empty), memory_kib)
            .map_err(|error| header_memory_error(error, memory))?
    };
    hashed.input.check()?;
    Ok((
        archive,
        Header {
            revision: hashed.digest.finalize(),
            data_end,
            size: header_size,
            encrypted: password.is_some(),
        },
    ))
}

fn header_uint(input: &[u8]) -> Option<(u64, &[u8])> {
    let (&first, tail) = input.split_first()?;
    let extra = first.leading_ones() as usize;
    let (low, rest) = tail.split_at_checked(extra)?;
    let mut bytes = [0; 8];
    bytes[..extra].copy_from_slice(low);
    if extra < bytes.len() {
        bytes[extra] = first & (0x7f >> extra);
    }
    Some((u64::from_le_bytes(bytes), rest))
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
                .is_some_and(|cause| cause.is::<lzma_rust2::EncoderCancelled>()) =>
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
    if error.kind() == io::ErrorKind::InvalidInput {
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
        if block
            .coders
            .iter()
            .any(|coder| coder.input_stream_count() != 1)
        {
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
        let (_, coder) = chain
            .next()
            .ok_or_else(|| invalid("missing packed coder"))?;
        let method = Method::of(coder)?;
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
            // and a length-preserving filter.
            let encrypted_index = BlockDecoderSpec::encrypted_index(block);
            if decoder.is_ok()
                && (0..block.coders.len())
                    .filter(|&index| Some(index) != encrypted_index)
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

fn kind(record: &SevenZipEntry) -> EntryKind {
    let mode = record.windows_attributes >> 16;
    // p7zip and 7-Zip extend Windows attributes with Unix mode in the high
    // word. Decline all links, reparse points, and other special objects.
    if record.is_anti_item
        || (record.has_windows_attributes
            && (record.windows_attributes & 0x400 != 0
                || !matches!(mode & 0o170000, 0 | 0o100000 | 0o040000)))
    {
        EntryKind::Special
    } else if record.is_directory {
        EntryKind::Directory
    } else {
        EntryKind::File
    }
}

fn entry_at(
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
    ArchiveEntry {
        id: index as EntryId,
        name: NameResolution {
            display,
            encoding: None,
            provenance: NameProvenance::SourceName,
            state: NameState::Resolved,
            diagnostics: Vec::new(),
            candidates: Vec::new(),
            selected_candidate: None,
        },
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
        unix_mode: None,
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
        link: None,
    }
}

#[derive(Debug)]
struct Session {
    archive: Archive,
    blocks: Vec<BlockLayout>,
    path: PathBuf,
    /// Where the archive starts in its file: after the program of a
    /// self-extracting archive, else 0. Every offset of the archive counts
    /// from it.
    start: u64,
    identity: Handle,
    stamp: SourceStamp,
    limits: ArchiveLimits,
    metadata: Header,
    /// The least the decoded header can hold, which each preview decodes
    /// again.
    header_bytes: u64,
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
        header_password(&password).map(Some)
    }

    /// Note that a decoded encrypted block matched its CRC, which proves the
    /// password.
    fn password_proven(&self) {
        self.password_checked.store(true, Ordering::Relaxed);
    }

    /// Whether rechecking the header, as each preview does, keeps to the
    /// entry count and the header allowance of `limits`: what an open under
    /// them would accept.
    fn recheck_within(&self, limits: &ArchiveLimits) -> bool {
        self.archive.files.len() as u64 <= limits.max_entries
            && header_memory(limits).limit_for(self.header_bytes).is_none()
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
        let unchanged = |file: &File| -> Result<bool, ArchiveError> {
            Ok(SourceStamp::read(file)? == self.stamp && binding.matches(&self.identity))
        };
        if !unchanged(reader.one_file()?)? {
            return Err(ArchiveError::SourceChanged);
        }
        let key = self.header_key()?;
        match read_header(reader, limits, key.as_ref()) {
            Ok((_, header)) if header == self.metadata && unchanged(reader.one_file()?)? => Ok(()),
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
