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
mod rewrite;
#[cfg(test)]
mod rewrite_tests;
#[cfg(test)]
mod sfx_tests;
mod stream;
#[cfg(test)]
mod tests;

pub(in crate::archive) use create::new_rar_destination;
pub use create::{
    RAR_CREATE_POLICY, RAR_DEFAULT_LEVEL, RAR_LEVELS, RarVersion, RarWriteOptions,
    SOLID_RAR4_WARNING, check_rar_creation, create_rar,
};

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use same_file::Handle;

use rars::filename::LegacyNameEncoding;
use rars::{
    Archive, ArchiveFamily, ArchiveMember, ArchiveMemberDetail, ArchiveMemberHash,
    ArchiveReadOptions, ArchiveReader, ErrorKind, ReadCancellation,
};
use sha2::{Digest, Sha256};

use super::metadata_policy::{MetadataOperation, MetadataPolicy};
use super::registry::{
    ArchiveContents, ArchiveProvider, ArchiveSession, OpenedArchive, ProviderSource, WrittenArchive,
};
use super::zip_metadata::policy::{EXTRACT_DEFAULT, EXTRACT_SELECTED, EXTRACT_SHARED};
use super::{
    ArchiveCapability, ArchiveEdits, ArchiveEntry, ArchiveError, ArchiveLimits, ArchiveStream,
    CancellationToken, EntryAccess, EntryChecksum, EntryFacts, EntryId, EntryKind, EntryLink,
    FilenameChoice, FilenameEncoding, FilenamePolicy, FormatCapabilities, FormatDetail,
    ModifiedTime, NameProvenance, NameResolution, NameState, ProviderDescriptor,
    ProviderMetadataProperties, Publication, ReviewRewrite, RewriteMetadataPreview, StreamLimits,
};

/// The provider ID in descriptors and support records.
pub const RAR_PROVIDER: &str = "rars";
/// The version of ArcForge's copy, as `vendor/rars/Cargo.toml` declares it.
pub const RARS_VERSION: &str = "0.13.2+arcforge";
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
];

const RAR_EXTRACT_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extraction uses filesystem times and default output permissions. Comments, recovery records and other RAR metadata stay in the archive.",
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
        // Encrypted entries are listed and refused until passwords (#49).
        encrypted_content: false,
        // A volume set is refused until #84 resolves its parts.
        multi_disk: false,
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

    fn open(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_at(source, policy, limits, cancel, None)
    }

    fn open_after_program(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        self.open_found(source, policy, limits, cancel, None)
    }
}

/// How many places that hold a RAR signature are tried after a program,
/// in order, before the file is taken for a program alone.
const PROGRAM_CANDIDATES: usize = 32;

/// The bytes the search after a program reads at a time, between checks
/// for cancellation.
const SCAN_CHUNK: u64 = 1 << 20;

/// The archive rars reads from `file` when it starts at `start`, the bytes
/// before it hidden.
fn parse_at(
    file: &File,
    start: u64,
    read: &Arc<AtomicU64>,
    options: ArchiveReadOptions<'_>,
) -> Result<Archive, rars::Error> {
    let source = Counted {
        file: file.try_clone()?,
        read: Arc::clone(read),
        start,
    };
    ArchiveReader::read_reader_with_options(source, options)
}

/// The archive in `file` and where it starts: at the start of the file, or
/// after a program, as in a self-extracting archive. `None` when the file
/// does not start with an archive and none follows a program.
fn locate(
    file: &File,
    read: &Arc<AtomicU64>,
    options: ArchiveReadOptions<'_>,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<Option<(Archive, u64)>, ArchiveError> {
    let mut reader = file.try_clone()?;
    reader.rewind()?;
    let mut head = Vec::with_capacity(SIGNATURE_RAR5.len());
    (&mut reader)
        .take(SIGNATURE_RAR5.len() as u64)
        .read_to_end(&mut head)?;
    read.fetch_add(head.len() as u64, Ordering::Relaxed);
    if rars::detect_archive_family(&head).is_some() {
        // As before #423: after a RAR 1.3 signature at the start, rars still
        // looks for a later RAR 1.5 or RAR 5 one, which takes precedence.
        let archive = parse_at(file, 0, read, options).map_err(|error| map_error(&error, None))?;
        return Ok(Some((archive, 0)));
    }
    after_program(file, read, options, limits, cancel)
}

/// The first archive rars opens after a program, within the first 8 MiB
/// rars searches. Each place that holds a RAR 1.5 or RAR 5 signature is
/// tried in turn, since a program may hold those bytes as a constant; their
/// headers carry checksums, so a constant does not pass for an archive.
/// RAR 1.3 headers carry none, so a RAR 1.3 signature counts only after a
/// program that RAR 1.4 marked as its self-extractor, with "RSFX" at offset
/// 28 (see `vendor/rars/tests/fixtures/LICENSES.md`).
///
/// A RAR 4 main header is short and its checksum only 16 bits, so a program
/// may hold one by chance or as a template. After a program, an archive
/// counts only if it holds a member or reaches its end; an empty one that
/// breaks off is not taken for the archive. `None` when nothing counts.
fn after_program(
    file: &File,
    read: &Arc<AtomicU64>,
    options: ArchiveReadOptions<'_>,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<Option<(Archive, u64)>, ArchiveError> {
    let length = file.metadata()?.len();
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
    let mut reader = file.try_clone()?;
    reader.rewind()?;
    let mut reader = reader.take(scan_length);
    loop {
        cancel.check()?;
        let count = (&mut reader).take(SCAN_CHUNK).read_to_end(&mut scan)?;
        read.fetch_add(count as u64, Ordering::Relaxed);
        if count == 0 {
            break;
        }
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
        match parse_at(file, start as u64, read, options) {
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
                return Err(map_error(&error, None));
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
    /// caller knows, as a save does that wrote it after a program; without
    /// it the archive is looked for.
    pub(super) fn open_at(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        start: Option<u64>,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_found(source, policy, limits, cancel, start)?
            .ok_or_else(no_archive_after_program)
    }

    /// As [`Self::open_at`], with `None` when the file does not start with
    /// an archive and none follows a program. Every other failure is the
    /// archive's own and is reported as it is.
    fn open_found(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        start: Option<u64>,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        let ProviderSource { path, file } = source;
        let stamp = Stamp::of(&file)?;
        let token = ReadCancellation::from_flag(cancel.shared_flag());
        let options = ArchiveReadOptions::new()
            .with_cancellation(&token)
            .with_max_header_count(limits.max_entries.saturating_add(16))
            .with_max_header_bytes(limits.max_metadata_bytes);
        let identity = Handle::from_file(file.try_clone()?)?;
        let read = Arc::new(AtomicU64::new(0));
        let (archive, start) = match start {
            Some(start) => {
                let archive = parse_at(&file, start, &read, options)
                    .map_err(|error| map_error(&error, None))?;
                if start != 0 && archive.sfx_offset() != 0 {
                    return Err(ArchiveError::InvalidArchive(
                        "the RAR archive does not start where it was written".into(),
                    ));
                }
                (archive, start)
            }
            None => match locate(&file, &read, options, limits, cancel)? {
                Some(found) => found,
                None => return Ok(None),
            },
        };
        cancel.check()?;
        if archive.is_volume() {
            return Err(ArchiveError::Unsupported(
                "this archive is one part of a RAR volume set; opening volume sets is planned in #84".into(),
            ));
        }
        let members: Vec<ArchiveMember> = archive.members().collect();
        if members.len() as u64 > limits.max_entries {
            return Err(ArchiveError::LimitExceeded("archive entry count".into()));
        }
        let detected = archive
            .detect_legacy_name_encoding()
            .and_then(filename_encoding);
        let mut warnings = Vec::new();
        let mut comment_read = CommentRead::Read;
        let comment = match archive.comment_with_options(
            ArchiveReadOptions::new()
                .with_cancellation(&token)
                .with_max_member_output_bytes(COMMENT_LIMIT)
                .with_rar50_dictionary_size_limit(COMMENT_DICTIONARY_LIMIT),
        ) {
            // RAR's own comment editor ends the text with a NUL, which is
            // not part of what the user wrote.
            Ok(comment) => comment.map(|mut comment| {
                while comment.last() == Some(&0) {
                    comment.pop();
                }
                comment
            }),
            // An encrypted comment needs the password; the archive still opens.
            Err(error) if is_password_error(&error) => {
                comment_read = CommentRead::Encrypted;
                None
            }
            Err(error) if error.kind() == ErrorKind::Cancelled => {
                return Err(ArchiveError::Cancelled);
            }
            // The comment is not part of any file: one that is damaged or
            // larger than RAR writes leaves the files readable, but a save
            // could not keep it.
            Err(error) if error.kind() == ErrorKind::ResourceLimit => {
                comment_read = CommentRead::Unreadable;
                warnings.push(format!(
                    "The archive comment is larger than {} and is not shown.",
                    size_text(COMMENT_LIMIT)
                ));
                None
            }
            Err(error) => {
                comment_read = CommentRead::Unreadable;
                warnings.push(format!("The archive comment cannot be read: {error}."));
                None
            }
        };
        cancel.check()?;
        let facts = ArchiveFacts::of(&archive, &members);
        let (sources, data) = resolve_references(&members);
        let entries = build_entries(&members, &sources, policy, detected, cancel)?;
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
        let edit_blocker = rewrite::editing_blocker(&archive, &members, &facts, comment_read);
        let mut disabled = Vec::new();
        if let Some(reason) = &edit_blocker {
            warnings.push(format!("Editing is turned off: {reason}."));
            disabled.push(ArchiveCapability::SaveCopy);
        }
        let legacy_separator = b"\\/".iter().copied().find(|separator| {
            members
                .iter()
                .any(|member| member.meta.name_bytes().contains(separator))
        });
        let revision = metadata_revision(&stamp, start, &members, comment.as_deref());
        let session = RarSession {
            path,
            file: Mutex::new(file),
            stamp,
            start,
            archive,
            members,
            sources,
            data,
            detected,
            comment,
            facts,
            read,
            identity,
            revision: revision.clone(),
            edit_blocker,
            legacy_separator,
        };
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

/// Facts about the whole archive that Info shows.
#[derive(Clone, Debug, Default)]
struct ArchiveFacts {
    version: &'static str,
    solid: bool,
    locked: bool,
    recovery_record: bool,
    headers_encrypted: bool,
    encrypted_members: usize,
}

impl ArchiveFacts {
    fn of(archive: &Archive, members: &[ArchiveMember]) -> Self {
        let mut facts = Self {
            encrypted_members: members
                .iter()
                .filter(|member| member.meta.is_encrypted)
                .count(),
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
) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let mut entries = Vec::with_capacity(members.len());
    for (index, member) in members.iter().enumerate() {
        if index % 1024 == 0 {
            cancel.check()?;
        }
        let id = index as EntryId;
        let kind = member_kind(member);
        let name = resolve_name(member, policy.choice_for(id), detected);
        let (modified_time, modified) = modified_time(member);
        let mode = unix_mode(member);
        let mut warnings = Vec::new();
        if member.meta.is_encrypted {
            warnings.push("Encrypted; ArcForge cannot ask for RAR passwords yet (#49).".to_owned());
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

fn is_password_error(error: &rars::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::PasswordRequired | ErrorKind::BadPassword
    )
}

/// The largest RAR 5 and 7 dictionary a read allocates, as official RAR
/// allows by default ("RAR refuses to unpack archives with dictionary
/// exceeding 4 GB", rar.txt, `-md`). A larger one is refused per entry.
pub(super) const DICTIONARY_LIMIT: u64 = 4 << 30;

/// The longest archive comment opening decodes. RAR itself writes at most
/// 256 KiB; a crafted header can declare gigabytes packed from a few bytes.
const COMMENT_LIMIT: u64 = 1 << 20;
/// The largest dictionary a RAR 5 comment may ask for while opening.
const COMMENT_DICTIONARY_LIMIT: u64 = 64 << 20;

/// The ArcForge error for a rars error, for `entry` when it belongs to one.
pub(super) fn map_error(error: &rars::Error, entry: Option<EntryId>) -> ArchiveError {
    let message = error.to_string();
    if let rars::Error::Rar50DictionaryLimitExceeded { limit, required } = error.root_cause() {
        return ArchiveError::Unsupported(format!(
            "the entry needs a {} dictionary; ArcForge reads up to {}, as RAR does by default (#405)",
            size_text(*required),
            size_text(*limit)
        ));
    }
    match error.kind() {
        ErrorKind::PasswordRequired => ArchiveError::PasswordRequired { entry_id: entry },
        ErrorKind::BadPassword => ArchiveError::WrongPassword { entry_id: entry },
        ErrorKind::Cancelled => ArchiveError::Cancelled,
        ErrorKind::SourceChanged => ArchiveError::SourceChanged,
        ErrorKind::ResourceLimit => ArchiveError::LimitExceeded(message),
        ErrorKind::UnsupportedFormat | ErrorKind::UnsupportedFeature => {
            ArchiveError::Unsupported(message)
        }
        ErrorKind::Io => ArchiveError::Io(message),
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
    file: Mutex<File>,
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
    detected: Option<FilenameEncoding>,
    comment: Option<Vec<u8>>,
    facts: ArchiveFacts,
    /// Bytes rars has read from the archive file, for the read totals and
    /// the read limit of a stream.
    read: Arc<AtomicU64>,
    /// The opened file, to check that the path still names it.
    identity: Handle,
    /// The metadata revision the snapshot carries.
    revision: String,
    /// Why Save is turned off for this archive, if it is.
    edit_blocker: Option<String>,
    /// The folder separator RAR 1.5 to 4 names in this archive use, if any
    /// name has one.
    legacy_separator: Option<u8>,
}

/// The archive file as rars reads it, counting the bytes. Positions count
/// from `start`, where the archive begins after a program, so rars reads a
/// self-extracting archive as an archive at the start of a file: its offsets
/// stay relative to the archive, and a save writes the archive alone after
/// the program it copies.
struct Counted {
    file: File,
    read: Arc<AtomicU64>,
    start: u64,
}

impl Read for Counted {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.file.read(buffer)?;
        self.read.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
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
        self.file.seek(to)?.checked_sub(self.start).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the start of the archive",
            )
        })
    }
}

impl RarSession {
    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        let file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if Stamp::of(&file)? == self.stamp {
            Ok(())
        } else {
            Err(ArchiveError::SourceChanged)
        }
    }

    /// Open the archive's path again and check that it still names the
    /// opened, unchanged file. The new handle has a file offset of its own.
    fn reopen(&self) -> Result<File, ArchiveError> {
        let file = File::open(&self.path).map_err(|_| ArchiveError::SourceChanged)?;
        if Handle::from_file(file.try_clone()?)? != self.identity || Stamp::of(&file)? != self.stamp
        {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(file)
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
        Self::check_data(member, id)?;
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
    /// not encrypted, not split across volumes and within the dictionary
    /// limit.
    fn check_data(member: &ArchiveMember, id: EntryId) -> Result<(), ArchiveError> {
        if member.meta.is_encrypted {
            return Err(ArchiveError::PasswordRequired { entry_id: Some(id) });
        }
        if member.meta.is_split_before || member.meta.is_split_after {
            return Err(ArchiveError::Unsupported(
                "the entry continues in another volume; volume sets are planned in #84".into(),
            ));
        }
        if let Some(required) = dictionary_bytes(member).filter(|&size| size > DICTIONARY_LIMIT) {
            return Err(ArchiveError::Unsupported(format!(
                "the entry needs a {} dictionary; ArcForge reads up to {}, as RAR does by default (#405)",
                size_text(required),
                size_text(DICTIONARY_LIMIT)
            )));
        }
        Ok(())
    }

    /// Where the archive starts in the file: after the program of a
    /// self-extracting archive, else 0.
    fn archive_start(&self) -> u64 {
        self.start.saturating_add(self.archive.sfx_offset() as u64)
    }

    fn format_details(&self) -> Vec<FormatDetail> {
        let facts = &self.facts;
        let mut details = Vec::new();
        let mut push = |label, value: String| details.push(FormatDetail { label, value });
        push("Version", facts.version.to_owned());
        let start = self.archive_start();
        if start != 0 {
            push("Self-extracting", "Yes".to_owned());
            push("Archive starts at", format!("byte {}", grouped(start)));
        }
        push("Solid", if facts.solid { "Yes" } else { "No" }.to_owned());
        push(
            "Recovery record",
            if facts.recovery_record { "Yes" } else { "No" }.to_owned(),
        );
        if facts.locked {
            push("Locked", "Yes".to_owned());
        }
        if facts.encrypted_members > 0 {
            push("Encrypted entries", facts.encrypted_members.to_string());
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
        let mut push = |label, value: String| details.push(FormatDetail { label, value });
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

/// A count with its thousands grouped, as Info shows exact byte counts.
fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index != 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// A size as Info shows it: whole KiB, MiB or GiB where it divides evenly.
fn size_text(bytes: u64) -> String {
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

impl ArchiveSession for RarSession {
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
            volume_count: entry.is_none().then_some(1),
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
        let file = self.reopen()?;
        let archive = parse_at(
            &file,
            self.start,
            &Arc::default(),
            ArchiveReadOptions::new()
                .with_cancellation(&token)
                .with_max_header_count(limits.max_entries.saturating_add(16))
                .with_max_header_bytes(limits.max_metadata_bytes),
        )
        .map_err(|error| map_error(&error, None))?;
        let members: Vec<ArchiveMember> = archive.members().collect();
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

    fn reinterpret(
        &self,
        policy: &FilenamePolicy,
        cancel: &CancellationToken,
    ) -> Result<Vec<ArchiveEntry>, ArchiveError> {
        policy.validate().map_err(ArchiveError::Unsupported)?;
        build_entries(&self.members, &self.sources, policy, self.detected, cancel)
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
        self.check_unchanged()?;
        let token = ReadCancellation::from_flag(cancel.shared_flag());
        // A solid member needs the members before it decoded; that work
        // counts against the compressed preview budget.
        let options = ArchiveReadOptions::new()
            .with_cancellation(&token)
            .with_max_member_output_bytes(limits.max_preview_bytes)
            .with_rar50_dictionary_size_limit(DICTIONARY_LIMIT)
            .with_solid_skip_budget(
                limits
                    .max_preview_compressed_bytes
                    .max(limits.max_read_bytes),
            );
        let bytes = self
            .archive
            .read_member_at_with_options(index, options)
            .map_err(|error| map_error(&error, Some(entry)))?
            .ok_or(ArchiveError::EntryNotFound(entry))?;
        self.check_unchanged()?;
        cancel.check()?;
        Ok(bytes)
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

    fn disabled_reason(&self, capability: ArchiveCapability) -> Option<String> {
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

    fn save_limits(&self, _requested: &StreamLimits) -> StreamLimits {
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
        _limits: &StreamLimits,
        cancel: &CancellationToken,
        review: Option<&ReviewRewrite<'_>>,
    ) -> Result<WrittenArchive, ArchiveError> {
        rewrite::save(
            self,
            policy,
            edits,
            destination,
            publication,
            cancel,
            review,
        )
    }
}
