//! Save deletions, renames and a changed comment to a RAR archive (#83).
//!
//! rars writes the whole archive again. Its rewrite builder holds every
//! member with its name, times, attributes, comment and link, and the source's
//! format, solid mode, checksum type, recovery record and quick-open setting.
//! ArcForge applies the staged edits to that builder by member index, which is
//! also the entry ID.
//!
//! A file of a non-solid archive keeps its packed data: rars copies it behind
//! a header written again, as RAR does, so a save reads and writes about the
//! archive's size once and decodes nothing it keeps (#448). The files of a
//! solid archive, whose data depends on the files before them, are decoded
//! from the source in one pass, each checked against its stored checksum,
//! and packed again at the highest level the source used, with RAR's
//! settings for that level.
//!
//! The output goes into the same private stage beside the destination as a
//! ZIP save. Before publication the stage is read with rars: it must list
//! every retained member in order with its planned name, kind, size,
//! attributes, host system, modification time and checksums, keep the
//! archive's version, solid mode and recovery record and hold the planned
//! comment. A copied file must list the source's packed size, method and
//! dictionary as well. Every file packed again must decode to the size and
//! CRC32 the source recorded, or carry the source's BLAKE2sp, which rars
//! checks while decoding. A copied file is not decoded: its data is the
//! source's, and Test checks it as it checked the source. The stage is then
//! published as a ZIP save is:
//! an exclusive hard link for a new file, one atomic rename over a file being
//! replaced, which keeps that file's permissions, group, extended attributes
//! and download mark.
//!
//! A self-extracting archive (#423) keeps its program: the stage starts with
//! the source's bytes before the archive, copied as they are, and rars writes
//! the archive after them. The read-back compares those bytes with the
//! source and reads the archive from where it was written.
//!
//! As for creating a RAR, the ZIP write limits do not apply: the work has no
//! time or size limit and stops when canceled.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError};

use crc32fast::Hasher;
use rars::{
    Archive, ArchiveFamily, ArchiveMember, ArchiveMemberDetail, ArchiveMemberHash,
    ArchiveMemberRef, ArchiveReadOptions, Builder, ExtractionDecision, ExtractionErrorAction,
    ReadCancellation, RewritePayload, RewriteStaging, StoredTimestamp, WriteOperation,
    WriteProgress, WriteProgressEvent, WriterResources,
};
use same_file::Handle;

use super::super::destination::DestinationParent;
use super::super::free_space::{SpaceChecked, SpaceWatch};
use super::super::metadata_policy::{
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope,
};
use super::super::provider::{
    ExistingTarget, FileReview, ReviewBinding, RewriteFileStamp, SourceStamp, StagingZip,
    carry_file_metadata, review_id, verify_reviewed_stage,
};
use super::super::registry::{ArchiveProvider, ProviderSource, WrittenArchive};
use super::super::source::ReadMeter;
use super::super::write_budget::{WriteBudget, check_entries};
use super::super::{
    ArchiveCapabilities, ArchiveEdits, ArchiveError, ArchiveLimits, ArchivePassword,
    CancellationToken, EditReport, EntryId, FilenameChoice, FilenamePolicy, MAX_RAR_COMMENT_BYTES,
    MAX_RAR15_COMMENT_BYTES, PasswordEvidence, Publication, ReviewRewrite, RewriteCommentChange,
    RewriteMetadataPreview, StreamLimits, WorkPhase, WorkProgressSink,
};
use super::rar5_settings;
use super::{
    ArchiveFacts, COMMENT_MEMORY, CommentRead, DICTIONARY_MAX, MemberKind, RAR_DEFAULT_LEVEL,
    RarProvider, RarSession, codec_id, dictionary_bytes, map_error, member_crc32, member_kind,
    method_level, parse_at, size_text,
};

const REWRITE_RULES: &[MetadataRule] = &[
    MetadataRule {
        field: MetadataField::ModificationTime,
        action: MetadataAction::Preserve,
        description: "Each retained entry keeps its stored times.",
    },
    MetadataRule {
        field: MetadataField::Permissions,
        action: MetadataAction::Preserve,
        description: "Each retained entry keeps its Unix mode or Windows attributes.",
    },
    MetadataRule {
        field: MetadataField::Comments,
        action: MetadataAction::Preserve,
        description: "Entry comments are kept, and the archive comment unless an edit changes it.",
    },
    MetadataRule {
        field: MetadataField::LinksAndSpecialFiles,
        action: MetadataAction::Preserve,
        description: "Links are kept. A hard link or file copy follows its target when the target is renamed; deleting its target is refused.",
    },
];

pub(super) const RAR_REWRITE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Rewrite,
    "Save keeps each retained entry's times, attributes, comments and links, and the archive's format, solid mode, checksum type, recovery record and quick-open data. The files of a non-solid archive keep their packed data. The files of a solid archive are packed again at the highest level it used, so a stored file may be compressed.",
    &[MetadataRuleGroup {
        scope: MetadataScope::RetainedEntries,
        rules: REWRITE_RULES,
    }],
);

/// Why rars cannot rewrite this archive with everything it holds, or `None`
/// when it can. The checks read only headers.
/// The largest RAR 1.5 to 4 link target a save decodes.
const LINK_TARGET_LIMIT: u64 = 64 << 10;

pub(super) fn editing_blocker(
    archive: &Archive,
    members: &[ArchiveMember],
    facts: &ArchiveFacts,
    comment: CommentRead,
) -> Option<String> {
    // Encryption does not stop editing: a save writes everything encrypted
    // again with the session's password, behind encrypted headers (#402) and
    // readable ones (#507), with the cipher the file has. RAR 1.3 archives
    // are refused below for another reason.
    // A file of a solid archive is packed again under a new key, which
    // changes the MACs of its checksums. ArcForge checks its CRC32 against
    // the source's MAC; it has no BLAKE2sp of its own to check a BLAKE2sp
    // MAC with.
    if facts.solid
        && let Some(member) =
            members
                .iter()
                .zip(archive.member_refs())
                .find_map(|(member, file)| {
                    (member_kind(member) == MemberKind::File
                        && member_crc32(member).is_none()
                        && checksum_mac_key(file).is_some())
                    .then_some(member)
                })
    {
        return Some(format!(
            "{} is encrypted and checked by a BLAKE2sp MAC alone, which ArcForge cannot check once the solid archive is packed again",
            String::from_utf8_lossy(&member.meta.name)
        ));
    }
    if comment == CommentRead::Unreadable {
        return Some("the archive comment cannot be read, so a save would lose it".into());
    }
    if matches!(archive, Archive::Rar13(_)) {
        return Some("RAR 1.3 archives record no CRC32 to check the written files against".into());
    }
    if facts.locked {
        return Some("the archive is locked, and RAR does not change a locked archive".into());
    }
    if let Some(member) = members
        .iter()
        .find(|member| rar5_algorithm(member).is_some_and(|version| version > 1))
    {
        return Some(format!(
            "{} is packed with a compression method ArcForge does not know",
            String::from_utf8_lossy(&member.meta.name)
        ));
    }
    // The files of a solid archive are decoded and packed again; those of a
    // non-solid one keep their packed data, so RAR 7 files are copied as
    // they are. Plan::new refuses a RAR 7 file the writer would pack again.
    if facts.solid && members.iter().any(|member| codec_id(member) == "rar7") {
        return Some(RAR7_REPACK.into());
    }
    if let Some(member) = members.iter().find(|member| {
        member_kind(member) == MemberKind::File
            && member_crc32(member).is_none()
            && member_blake2(member).is_none()
    }) {
        return Some(format!(
            "{} has no checksum to check its written data against",
            String::from_utf8_lossy(&member.meta.name)
        ));
    }
    // The writer decodes each RAR 1.5 to 4 link's target into memory; a real
    // path is far shorter than this.
    if let Some(member) = members.iter().find(|member| {
        member.is_legacy_unix_symlink() && member.meta.unpacked_size > LINK_TARGET_LIMIT
    }) {
        return Some(format!(
            "{} is a link whose target is larger than {}",
            String::from_utf8_lossy(&member.meta.name),
            size_text(LINK_TARGET_LIMIT)
        ));
    }
    let issues = archive.rewrite_preservation_issues();
    if !issues.is_empty() {
        return Some(format!(
            "the RAR writer cannot keep everything it holds: {}",
            issues.join("; ")
        ));
    }
    None
}

const RAR7_REPACK: &str = "files packed with RAR 7 compression would have to be packed again, and ArcForge has not verified the RAR writer's RAR 7 output";

/// The compression algorithm version of a RAR 5 file: 0 for RAR 5, 1 for
/// RAR 7, `None` for a stored file, a folder or an older format.
fn rar5_algorithm(member: &ArchiveMember) -> Option<u64> {
    match &member.detail {
        ArchiveMemberDetail::Rar50Plus {
            compression_info, ..
        } if !member.meta.is_stored && !member.meta.is_directory => Some(compression_info & 0x3f),
        _ => None,
    }
}

fn member_blake2(member: &ArchiveMember) -> Option<[u8; 32]> {
    match &member.detail {
        ArchiveMemberDetail::Rar50Plus {
            hash: Some(ArchiveMemberHash::Blake2sp(hash)),
            ..
        } => Some(*hash),
        _ => None,
    }
}

/// The salt and iteration count of the key a RAR 5 file's checksums are
/// MACs under, when they are.
fn checksum_mac_key(file: ArchiveMemberRef<'_>) -> Option<([u8; 16], u8)> {
    match file {
        ArchiveMemberRef::Rar50Plus(file) => file
            .encryption
            .as_ref()
            .filter(|encryption| encryption.flags & 0x0002 != 0)
            .map(|encryption| (encryption.salt, encryption.kdf_count)),
        _ => None,
    }
}

/// The keys `password` gives with the salt and iteration count `key`,
/// derived once for each pair.
fn derived_key(
    known: &mut Vec<(([u8; 16], u8), rars::crypto::rar50::Rar50Keys)>,
    password: &ArchivePassword,
    key: ([u8; 16], u8),
    cancel: &CancellationToken,
) -> Result<rars::crypto::rar50::Rar50Keys, ArchiveError> {
    if let Some((_, keys)) = known.iter().find(|(known, _)| *known == key) {
        return Ok(keys.clone());
    }
    cancel.check()?;
    let keys = rars::crypto::rar50::Rar50Keys::derive(password.expose(), key.0, key.1)
        .map_err(|error| ArchiveError::InvalidArchive(error.to_string()))?;
    known.push((key, keys.clone()));
    Ok(keys)
}

/// `options` reading with `password`.
fn with_password<'a>(
    mut options: ArchiveReadOptions<'a>,
    password: Option<&'a ArchivePassword>,
) -> ArchiveReadOptions<'a> {
    options.password = password.map(ArchivePassword::expose);
    options
}

/// The bytes the file comments of `archive` record that they decode to. A
/// RAR 1.5 to 4 file comment is a comment block in the file header, whose
/// 16-bit size follows the 7-byte block header; there is one per file, so
/// together they can still come to gigabytes. A comment of unknown size
/// counts as none here: decoding it under an output limit, as the save does
/// next, refuses it. A RAR 1.3 comment is stored as it is, in the header.
pub(super) fn recorded_file_comment_bytes(archive: &Archive) -> u64 {
    match archive {
        Archive::Rar50Plus(archive) => archive
            .blocks
            .iter()
            .skip_while(|block| !matches!(block, rars::rar50::Block::File(_)))
            .filter_map(|block| match block {
                rars::rar50::Block::Service(service) if service.name == b"CMT" => {
                    service.known_unpacked_size()
                }
                _ => None,
            })
            .fold(0, u64::saturating_add),
        Archive::Rar15To40(archive) => archive
            .files()
            .filter(|file| file.has_file_comment())
            .filter_map(|file| file.file_comment.get(7..9))
            .map(|size| u64::from(u16::from_le_bytes([size[0], size[1]])))
            .fold(0, u64::saturating_add),
        _ => 0,
    }
}

/// Whether the archive comment's data is encrypted. This is what the
/// archive says, whether or not the session could read the comment: a
/// save writes it again, so it needs the password either way.
pub(super) fn comment_data_encrypted(archive: &Archive) -> bool {
    match archive {
        Archive::Rar50Plus(archive) => archive
            .blocks
            .iter()
            .take_while(|block| !matches!(block, rars::rar50::Block::File(_)))
            .any(|block| {
                matches!(block, rars::rar50::Block::Service(service)
                    if service.name == b"CMT" && service.encrypted)
            }),
        Archive::Rar15To40(archive) => archive.new_subs().any(|sub| {
            matches!(sub.kind, rars::rar15_40::NewSubKind::ArchiveComment)
                && sub.file.is_encrypted()
        }),
        _ => false,
    }
}

impl RarSession {
    /// The password a save reads the source with and writes the archive
    /// with: the session's, for an archive with anything encrypted.
    fn save_password(&self) -> Option<ArchivePassword> {
        self.password().filter(|_| self.facts.needs_password())
    }

    /// Whether a save writes the archive comment's data encrypted: in RAR 5,
    /// behind encrypted headers and where the source's comment was. RAR 1.5
    /// to 4 has no encrypted comment of its own; encrypted headers hide it.
    fn comment_should_be_encrypted(&self) -> bool {
        matches!(self.archive, Archive::Rar50Plus(_))
            && (self.facts.headers_encrypted || self.facts.comment_encrypted)
    }

    fn check_editable(&self) -> Result<(), ArchiveError> {
        match &self.edit_blocker {
            Some(reason) => Err(ArchiveError::Unsupported(format!(
                "this RAR archive cannot be edited: {reason}"
            ))),
            None => Ok(()),
        }
    }

    fn legacy(&self) -> bool {
        !matches!(self.archive, Archive::Rar50Plus(_))
    }

    /// The bytes rars stores for `name`, an entry path as ArcForge shows
    /// it, for `member`. A folder's path may end in a slash; RAR stores none.
    fn stored_name(&self, member: &ArchiveMember, name: &str) -> Result<Vec<u8>, ArchiveError> {
        let path = name.strip_suffix('/').unwrap_or(name);
        let refuse = |reason: &str| ArchiveError::Unsupported(format!("{path}: {reason}"));
        if path.is_empty() {
            return Err(refuse("an entry needs a name"));
        }
        if path.contains('\0') {
            return Err(refuse("a RAR name cannot contain a NUL character"));
        }
        let bytes = if member.meta.family == ArchiveFamily::Rar50Plus {
            path.as_bytes().to_vec()
        } else {
            if !member.name_is_unicode() && !path.is_ascii() {
                return Err(ArchiveError::Unsupported(format!(
                    "{}: this entry stores its name in the code page of the computer that made the archive, so its new path {path} must be ASCII, also when a folder above it is renamed (#410)",
                    String::from_utf8_lossy(&member.meta.name)
                )));
            }
            // RAR 1.5 to 4 names from DOS, OS/2 and Windows separate folders
            // with a backslash; keep the convention the archive already uses.
            if self.legacy_backslash(member) {
                path.replace('/', "\\").into_bytes()
            } else {
                path.as_bytes().to_vec()
            }
        };
        // Leave room for the rest of a RAR 1.5 to 4 header, whose size is
        // 16 bits, and for a Unicode name's second encoding.
        if self.legacy() && bytes.len() > usize::from(u16::MAX) / 4 {
            return Err(ArchiveError::LimitExceeded(format!(
                "{path}: the name is too long for a RAR 1.5 to 4 header"
            )));
        }
        rars::filename::validate_entry_name(bytes).map_err(|error| refuse(&error.to_string()))
    }

    fn legacy_backslash(&self, member: &ArchiveMember) -> bool {
        let raw = member.meta.name_bytes();
        if raw.contains(&b'\\') {
            return true;
        }
        if raw.contains(&b'/') {
            return false;
        }
        match self.legacy_separator {
            Some(separator) => separator == b'\\',
            None => member.meta.host_os != Some(3),
        }
    }
}

pub(super) fn check_rename(
    session: &RarSession,
    entry: EntryId,
    name: &str,
) -> Result<(), ArchiveError> {
    session.check_editable()?;
    let member = session.member(entry)?;
    session.stored_name(member, name).map(|_| ())
}

/// The most bytes a new archive comment of `session` may have: the 256 KB
/// official RAR writes, or less where the comment block a save writes
/// holds less. An existing longer comment is kept as it is.
pub(super) fn comment_limit(session: &RarSession) -> usize {
    match writes_rar15_comment_block(&session.archive) {
        true => MAX_RAR15_COMMENT_BYTES,
        false => MAX_RAR_COMMENT_BYTES,
    }
}

/// Whether a save of `archive` writes its comment as the RAR 1.5 and 2.0
/// comment block, with a 16-bit size, rather than as a comment record. rars
/// keeps the version a RAR 1.5 to 4 archive needs, from its files, its
/// records and its extended times, and writes that block below RAR 2.9
/// (`preservation_version` and `uses_old_style_archive_comment` in rars).
/// A comment, recovery or producer record, encrypted headers or extended
/// times all need RAR 2.9 or later.
fn writes_rar15_comment_block(archive: &Archive) -> bool {
    let Archive::Rar15To40(archive) = archive else {
        return false;
    };
    let needs_rar29 = archive.main.has_encrypted_headers()
        || archive.files().any(|file| file.has_ext_time())
        || archive.new_subs().any(|sub| {
            matches!(
                sub.kind,
                rars::rar15_40::NewSubKind::ArchiveComment
                    | rars::rar15_40::NewSubKind::RecoveryRecord
            )
        });
    let version = archive
        .files()
        .map(|file| file.unp_ver)
        .chain(archive.new_subs().map(|sub| sub.file.unp_ver))
        .max()
        .unwrap_or(15);
    !needs_rar29 && version < 29
}

pub(super) fn check_comment(session: &RarSession, comment: &str) -> Result<(), ArchiveError> {
    session.check_editable()?;
    let limit = comment_limit(session);
    if comment.len() > limit {
        let holds = match limit {
            MAX_RAR15_COMMENT_BYTES => "the most a RAR 1.5 or 2.0 comment block holds",
            _ => "the 256 KB official RAR writes",
        };
        return Err(ArchiveError::LimitExceeded(format!(
            "archive comment longer than {limit} bytes of UTF-8, {holds}"
        )));
    }
    if comment.contains('\0') {
        return Err(ArchiveError::Unsupported(
            "a RAR comment cannot contain a NUL character, which RAR reads as its end".into(),
        ));
    }
    if session.legacy() && !comment.is_ascii() {
        return Err(ArchiveError::Unsupported(
            "a RAR 1.5 to 4 comment does not record its encoding, so ArcForge writes only ASCII text there".into(),
        ));
    }
    Ok(())
}

/// What one retained member must look like in the written archive.
struct Expected {
    /// The member's index in the source, and its entry ID there.
    source: usize,
    name: Vec<u8>,
    kind: MemberKind,
    size: u64,
    attributes: u64,
    /// The system that made the entry, which decides how its attributes
    /// read.
    host_os: Option<u64>,
    modified: Option<StoredTimestamp>,
    crc32: Option<u32>,
    blake2: Option<[u8; 32]>,
    /// The key the source's checksums of a file packed again are MACs
    /// under. The written file gets a key of its own, so its decoded CRC32
    /// is compared as a MAC under this one.
    mac: Option<rars::crypto::rar50::Rar50Keys>,
    renamed: bool,
    /// How the file is packed, when the writer copies its packed data from
    /// the source rather than packing it again.
    copied: Option<Packing>,
}

/// What a copied file's header says about its packed data.
#[derive(Debug, PartialEq, Eq)]
struct Packing {
    size: u64,
    codec: &'static str,
    level: Option<u8>,
    dictionary: Option<u64>,
}

impl Packing {
    fn of(member: &ArchiveMember) -> Self {
        Self {
            size: member.meta.packed_size,
            codec: codec_id(member),
            level: method_level(member),
            dictionary: dictionary_bytes(member),
        }
    }
}

/// How a file's header says its packed data is coded, beyond [`Packing`]:
/// RAR 5's whole compression information, solid flag included, or RAR 1.5
/// to 4's version, method and the flags that choose the dictionary and
/// solid mode. A copied file must keep it, or its data decodes differently.
#[derive(Debug, PartialEq, Eq)]
enum Coding {
    Rar5(u64),
    Legacy { version: u8, method: u8, flags: u16 },
    Other,
}

/// `LHD_SOLID` and the dictionary bits of a RAR 1.5 to 4 file header.
const LEGACY_CODING_FLAGS: u16 = 0x10 | 0xe0;

impl Coding {
    fn of(member: ArchiveMemberRef<'_>) -> Self {
        match member {
            ArchiveMemberRef::Rar50Plus(file) => Self::Rar5(file.compression_info),
            ArchiveMemberRef::Rar15To40(file) => Self::Legacy {
                version: file.unp_ver,
                method: file.method,
                flags: file.block.flags & LEGACY_CODING_FLAGS,
            },
            _ => Self::Other,
        }
    }
}

/// How the files a save copies without decoding were checked before it
/// wrote them (#448).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CopyCheck {
    /// Nothing checked them: no file is copied, or the source has no
    /// recovery record to check them against.
    Unchecked,
    /// The source's recovery record found the archive undamaged.
    RecoveryRecord,
    /// The recovery record found damage elsewhere, and every copied file
    /// decoded to its checksum.
    Decoded,
}

/// A checked save that has written nothing yet.
struct Plan {
    target: DestinationParent,
    existing: Option<ExistingTarget>,
    /// The opened source file, for its identity and metadata.
    source: Handle,
    source_stamp: SourceStamp,
    builder: Builder,
    payloads: Vec<RewritePayload>,
    expected: Vec<Expected>,
    comment: Option<Vec<u8>>,
    removed: usize,
}

impl Plan {
    fn new(
        session: &RarSession,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        cancel.check()?;
        session.check_editable()?;
        let ArchiveEdits {
            removed,
            renamed,
            utf8,
            archive_comment,
            new_folders,
            files,
        } = edits;
        if !utf8.is_empty() || !new_folders.is_empty() || !files.is_empty() {
            return Err(ArchiveError::Unsupported(
                "ArcForge can delete and rename RAR entries and change the comment; other edits are not available for RAR yet".into(),
            ));
        }
        if edits.is_empty() {
            return Err(ArchiveError::Unsupported(
                "make at least one change to the RAR archive before saving".into(),
            ));
        }
        let members = &session.members;
        if let Some(&id) = removed.last().filter(|&&id| id >= members.len() as EntryId) {
            return Err(ArchiveError::EntryNotFound(id));
        }
        let mut names = Vec::with_capacity(renamed.len());
        for (&id, name) in renamed {
            let member = session.member(id)?;
            if !removed.contains(&id) {
                names.push((id as usize, session.stored_name(member, name)?));
            }
        }
        if let Some(comment) = archive_comment {
            check_comment(session, comment)?;
        }
        let target = DestinationParent::open_file(
            destination,
            "choose a RAR filename under an existing parent",
        )?;
        let source = {
            let file = session.file.lock().unwrap_or_else(PoisonError::into_inner);
            Handle::from_file(file.try_clone()?)?
        };
        session.check_unchanged()?;
        let source_stamp = SourceStamp::of(source.as_file())?;
        let existing = if publication == Publication::NewFile {
            match target.parent.symlink_metadata(&target.leaf) {
                Ok(_) => return Err(target.exists_error()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.into()),
            }
        } else {
            Some(ExistingTarget::inspect(&target, &source, publication)?)
        };

        // Encrypted data is written again with the session's password, so a
        // save without one asks for it before reading anything (#507).
        if session.facts.needs_password() && session.password().is_none() {
            // Name the first encrypted file; RAR marks folders encrypted too.
            let first = |file: bool| {
                session.members.iter().position(|member| {
                    member.meta.is_encrypted && (!file || member_kind(member) == MemberKind::File)
                })
            };
            return Err(ArchiveError::PasswordRequired {
                entry_id: first(true)
                    .or_else(|| first(false))
                    .map(|index| index as EntryId),
            });
        }
        let token = ReadCancellation::from_flag(cancel.shared_flag());
        let password = session.save_password();
        // A comment the session could not read without the password is kept
        // all the same, and the save writes it again. Read it with the
        // password, which also refuses a wrong one before anything is
        // written when no file has a check value.
        let kept_comment = match &session.comment {
            None if session.facts.comment_encrypted => super::read_comment(
                &session.archive,
                password.as_ref().map(ArchivePassword::expose),
                &token,
                COMMENT_MEMORY,
            )
            .map_err(|error| map_error(&error, None))?,
            kept => kept.clone(),
        };
        // The builder decodes every file comment into memory at once, as
        // its writer takes each as one buffer; check them against the
        // memory comments may hold first, together by their recorded sizes
        // and each one as it decodes.
        let recorded = recorded_file_comment_bytes(&session.archive);
        if recorded > COMMENT_MEMORY {
            return Err(ArchiveError::Unsupported(format!(
                "the file comments in this archive come to {}, more than the {} of comments ArcForge holds in memory",
                size_text(recorded),
                size_text(COMMENT_MEMORY)
            )));
        }
        session
            .archive
            .member_comments_with_options(with_password(
                ArchiveReadOptions::new()
                    .with_cancellation(&token)
                    .with_max_member_output_bytes(COMMENT_MEMORY)
                    .with_max_rar50_dictionary_bytes(DICTIONARY_MAX),
                password.as_ref(),
            ))
            .map_err(|error| match error.root_cause() {
                rars::Error::MemberOutputLimitExceeded { .. } => ArchiveError::Unsupported(format!(
                    "a file comment in this archive is larger than {}, the most of one comment ArcForge holds in memory",
                    size_text(COMMENT_MEMORY)
                )),
                _ => rewrite_error(&error),
            })?;
        // The files of a non-solid archive keep their packed data and have
        // no payload; the others are decoded and packed again.
        let (builder, mut payloads) = session
            .archive
            .rewrite_builder_copying(with_password(
                ArchiveReadOptions::new()
                    .with_cancellation(&token)
                    .with_max_rar50_dictionary_bytes(DICTIONARY_MAX),
                password.as_ref(),
            ))
            .map_err(|error| rewrite_error(&error))?;
        let packed_again: HashSet<usize> = payloads.iter().map(|payload| payload.index).collect();
        cancel.check()?;
        // A fresh rewrite builder numbers the members in archive order, so a
        // builder ID is a member index and an entry ID.
        if !builder.member_ids().eq(0..members.len()) {
            return Err(ArchiveError::Unsupported(
                "the RAR writer numbered this archive's entries differently than ArcForge".into(),
            ));
        }
        let level = source_level(members);
        let mut builder = builder.compression_level(Some(level)).store(level == 0);
        // ArcForge's own RAR 5 level, as a new archive at that level packs.
        if !session.legacy()
            && let Some(settings) = rar5_settings(level)?
        {
            builder = builder.rar50_settings(settings);
        }
        let comment = match archive_comment {
            None => kept_comment,
            Some("") => None,
            Some(comment) => Some(comment.as_bytes().to_vec()),
        };
        // RAR encrypts the comment behind encrypted headers too, so a new
        // one must not be written in the clear; an encrypted comment behind
        // readable headers stays encrypted, and a plain one stays plain.
        // rars refuses a comment password for an archive without a comment.
        if let Some(password) = password
            .as_ref()
            .filter(|_| comment.is_some() && session.comment_should_be_encrypted())
        {
            builder = builder.archive_comment_password(Some(password.expose().to_vec()));
        }
        match archive_comment {
            None => {}
            Some("") => builder = builder.comment(None),
            Some(comment) => builder = builder.comment(Some(comment.as_bytes().to_vec())),
        }

        // A hard link or file copy takes its data from the nearest earlier
        // member with its target's name, so that member must stay.
        let targets = reference_targets(members);
        for (&reference, &target_index) in &targets {
            if removed.contains(&(target_index as EntryId))
                && !removed.contains(&(reference as EntryId))
            {
                return Err(ArchiveError::Unsupported(format!(
                    "{} cannot be deleted: {} is a hard link to it or a copy of it and takes its data from it; delete both or neither",
                    String::from_utf8_lossy(&members[target_index].meta.name),
                    String::from_utf8_lossy(&members[reference].meta.name),
                )));
            }
        }
        for &id in removed {
            builder
                .remove_by_id(id as usize)
                .map_err(|error| rewrite_error(&error))?;
        }
        payloads.retain(|payload| !removed.contains(&(payload.index as EntryId)));
        if let Some(member) = payloads
            .iter()
            .filter_map(|payload| members.get(payload.index))
            .find(|member| codec_id(member) == "rar7")
        {
            return Err(ArchiveError::Unsupported(format!(
                "this RAR archive cannot be saved: {}: {RAR7_REPACK}",
                String::from_utf8_lossy(&member.meta.name)
            )));
        }
        rename(&mut builder, members, &names)?;

        let new_names: BTreeMap<usize, &[u8]> = names
            .iter()
            .map(|(index, name)| (*index, name.as_slice()))
            .collect();
        let output_name = |index: usize| -> Vec<u8> {
            new_names
                .get(&index)
                .map_or_else(|| members[index].meta.name.clone(), |name| name.to_vec())
        };
        // Each key is derived once; RAR uses one for a whole archive.
        let refs: Vec<ArchiveMemberRef<'_>> = match &password {
            Some(_) => session.archive.member_refs().collect(),
            None => Vec::new(),
        };
        let mut keys: Vec<(([u8; 16], u8), rars::crypto::rar50::Rar50Keys)> = Vec::new();
        let mut mac_key = |index: usize| -> Result<_, ArchiveError> {
            let (Some(password), Some(key)) = (
                &password,
                refs.get(index).and_then(|file| checksum_mac_key(*file)),
            ) else {
                return Ok(None);
            };
            derived_key(&mut keys, password, key, cancel).map(Some)
        };
        let mut expected = Vec::with_capacity(members.len() - removed.len());
        for (index, member) in members.iter().enumerate() {
            if removed.contains(&(index as EntryId)) {
                continue;
            }
            let kind = match member_kind(member) {
                MemberKind::Reference { hard, .. } => MemberKind::Reference {
                    target: targets
                        .get(&index)
                        .map_or_else(Vec::new, |&target| output_name(target)),
                    hard,
                },
                kind => kind,
            };
            expected.push(Expected {
                source: index,
                name: output_name(index),
                kind,
                size: member.meta.unpacked_size,
                attributes: member.meta.file_attr,
                host_os: member.meta.host_os,
                modified: member.meta.stored_modification_time(),
                crc32: member_crc32(member).filter(|_| !member.meta.is_directory),
                blake2: member_blake2(member),
                mac: if packed_again.contains(&index) {
                    mac_key(index)?
                } else {
                    None
                },
                renamed: new_names.contains_key(&index),
                copied: (member_kind(member) == MemberKind::File && !packed_again.contains(&index))
                    .then(|| Packing::of(member)),
            });
        }
        Ok(Self {
            target,
            existing,
            source,
            source_stamp,
            builder,
            payloads,
            expected,
            comment,
            removed: removed.len(),
        })
    }

    fn publication(&self, requested: Publication) -> Publication {
        match &self.existing {
            Some(existing) if existing.is_source() => Publication::ReplaceSource,
            _ => requested,
        }
    }

    fn review(
        &self,
        session: &RarSession,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        publication: Publication,
        cancel: &CancellationToken,
    ) -> Result<Review, ArchiveError> {
        let source = (self.source.as_file(), session.path.as_path());
        let file = FileReview::capture(source, &self.target, self.existing.as_ref())?;
        let original = session.comment.as_deref().unwrap_or_default();
        let output = self.comment.as_deref().unwrap_or_default();
        let mut report = RewriteMetadataPreview {
            metadata_revision: session.revision.clone(),
            review_id: None,
            destination: self.target.path.to_string_lossy().into_owned(),
            native_destination: self.target.path.clone(),
            publication: self.publication(publication),
            archive_comment: (original != output).then_some(RewriteCommentChange {
                original_bytes: original.len(),
                output_bytes: output.len(),
            }),
            entries: Vec::new(),
            stream: None,
            encryption: None,
            change_warning: None,
            input_warnings: Vec::new(),
            file_metadata: file.metadata(),
        };
        report.review_id = review_id(
            ReviewBinding {
                format: "rar",
                source: (&session.path, self.source.as_file(), &self.source_stamp),
                target: &self.target,
                existing: self.existing.as_ref(),
                file: &file,
                report: &report,
                policy,
                edits,
            },
            &|| cancel.check(),
        )?;
        file.verify(source, &self.target, self.existing.as_ref())?;
        Ok(Review { report, file })
    }
}

struct Review {
    report: RewriteMetadataPreview,
    file: FileReview,
}

/// The level the retained files are packed at: the highest one the source's
/// compressed files used, 0 when every file is stored.
fn source_level(members: &[ArchiveMember]) -> u8 {
    members
        .iter()
        .filter(|member| member_kind(member) == MemberKind::File)
        .filter_map(|member| {
            if member.meta.is_stored {
                Some(0)
            } else {
                method_level(member)
            }
        })
        .max()
        .unwrap_or(RAR_DEFAULT_LEVEL)
        .min(5)
}

/// The member each hard link or file copy takes its data from, by index:
/// the nearest earlier file with the target's name.
fn reference_targets(members: &[ArchiveMember]) -> BTreeMap<usize, usize> {
    let mut targets = BTreeMap::new();
    for (index, member) in members.iter().enumerate() {
        let MemberKind::Reference { target, .. } = member_kind(member) else {
            continue;
        };
        if let Some(found) = members[..index].iter().rposition(|candidate| {
            candidate.meta.name == target
                && matches!(
                    member_kind(candidate),
                    MemberKind::File | MemberKind::Reference { .. }
                )
        }) {
            targets.insert(index, found);
        }
    }
    targets
}

/// Give the builder's members their new names. When a new name is still
/// held by another member, as in a swap, every renamed member first takes a
/// temporary name, so no step makes two members share a name.
fn rename(
    builder: &mut Builder,
    members: &[ArchiveMember],
    names: &[(usize, Vec<u8>)],
) -> Result<(), ArchiveError> {
    let changed: Vec<_> = names
        .iter()
        .filter(|(index, name)| members[*index].meta.name != *name)
        .collect();
    let held: HashSet<Vec<u8>> = builder.names().map(<[u8]>::to_vec).collect();
    if changed.iter().any(|(_, name)| held.contains(name)) {
        // An ASCII temporary name, so a RAR 2.9 to 4 name gains no Unicode
        // field it did not have. It must differ from every current and new
        // name.
        let taken =
            |name: &Vec<u8>| held.contains(name) || changed.iter().any(|(_, new)| new == name);
        for (index, _) in &changed {
            let mut temporary = format!("arcforge-rename-{index}").into_bytes();
            while taken(&temporary) {
                temporary.push(b'_');
            }
            builder
                .rename_by_id(*index, temporary)
                .map_err(|error| rewrite_error(&error))?;
        }
    }
    for (index, name) in changed {
        builder
            .rename_by_id(*index, name.clone())
            .map_err(|error| rewrite_error(&error))?;
    }
    Ok(())
}

fn rewrite_error(error: &rars::Error) -> ArchiveError {
    match error.root_cause() {
        rars::Error::UnrewritableEntry { name } => ArchiveError::Unsupported(format!(
            "the RAR writer cannot keep {}: its type or contents cannot be written again",
            String::from_utf8_lossy(name)
        )),
        rars::Error::NeedPassword => ArchiveError::PasswordRequired { entry_id: None },
        _ => match map_error(error, None) {
            ArchiveError::InvalidArchive(message) => {
                ArchiveError::Unsupported(format!("the RAR writer refused the edit: {message}"))
            }
            other => other,
        },
    }
}

/// Stops staging and writing when the caller cancels, and passes on how
/// many of the archive's `total` entries rars has packed and how many bytes
/// it has written to the stage. rars reports the bytes as it writes a RAR
/// 1.5 to 4 archive; a RAR 5 archive reports none until it is written.
struct Watch {
    cancel: CancellationToken,
    progress: WorkProgressSink,
    total: u64,
    entries: AtomicU64,
    bytes: AtomicU64,
    /// Stops the writer once the stage's volume has no more than its
    /// free-space reserve left: rars writes the stage itself.
    space: Option<SpaceWatch>,
}

impl Watch {
    fn new(cancel: &CancellationToken, progress: &WorkProgressSink, total: usize) -> Self {
        Self {
            cancel: cancel.clone(),
            progress: progress.clone(),
            total: total as u64,
            entries: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            space: None,
        }
    }

    fn keeping_reserve(self, space: SpaceWatch) -> Self {
        Self {
            space: Some(space),
            ..self
        }
    }

    /// The shortage that stopped the writer, if one did.
    fn shortage(&self) -> Option<ArchiveError> {
        self.space.as_ref().and_then(SpaceWatch::take_failure)
    }
}

impl WriteProgress for Watch {
    fn report(&self, event: WriteProgressEvent<'_>) {
        // rars may report from several threads; each count only grows.
        match event {
            WriteProgressEvent::EntryFinished {
                operation: WriteOperation::Compression,
                ..
            } => {
                self.entries.fetch_add(1, Ordering::Relaxed);
            }
            WriteProgressEvent::BytesWritten { completed_bytes }
            | WriteProgressEvent::Advanced {
                operation: WriteOperation::Emission,
                completed_bytes,
                ..
            } => {
                self.bytes.fetch_max(completed_bytes, Ordering::Relaxed);
            }
            _ => return,
        }
        self.progress.step(
            WorkPhase::Writing,
            self.entries.load(Ordering::Relaxed).min(self.total),
            self.total,
            self.bytes.load(Ordering::Relaxed),
        );
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled() || self.space.as_ref().is_some_and(SpaceWatch::exhausted)
    }
}

pub(super) fn preview(
    session: &RarSession,
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    publication: Publication,
    cancel: &CancellationToken,
) -> Result<RewriteMetadataPreview, ArchiveError> {
    let plan = Plan::new(session, edits, destination, publication, cancel)?;
    let review = plan.review(session, policy, edits, publication, cancel)?;
    session.check_unchanged()?;
    Ok(review.report)
}

/// Save the edited archive. It has no limit unless `limits` sets one: then
/// the retained entries, the time and the archive bytes read, the source
/// and the stage read back, are held to it.
#[allow(clippy::too_many_arguments)] // The session's save call, plus the session.
pub(super) fn save(
    session: &RarSession,
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    publication: Publication,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    review: Option<&ReviewRewrite<'_>>,
    progress: &WorkProgressSink,
) -> Result<WrittenArchive, ArchiveError> {
    // rars counts what it reads of the source in the session's counter.
    let budget = WriteBudget::new("RAR save", limits).counting(&session.read);
    budget.run(cancel, |cancel| {
        let plan = Plan::new(session, edits, destination, publication, cancel)?;
        check_entries(
            limits,
            "RAR save",
            plan.expected.iter().map(|retained| retained.size),
        )?;
        check_save_memory(session, &plan.expected, limits)?;
        save_planned(
            session,
            plan,
            policy,
            edits,
            publication,
            &budget,
            cancel,
            review,
            progress,
        )
    })
}

/// Whether the save may take the memory the windows of the files it decodes
/// need, before it reads any: in a solid archive the whole archive is
/// decoded to pack it again, else each file it keeps is decoded to check
/// it or to pack it again. The archive it writes and reads back has no
/// larger window: a copied file keeps its own, and a file packed again
/// gets a dictionary of at most 16 MiB fitted to its data.
fn check_save_memory(
    session: &RarSession,
    expected: &[Expected],
    limits: &StreamLimits,
) -> Result<(), ArchiveError> {
    let needed = if session.facts.solid {
        session.window_need(session.members.len().saturating_sub(1))
    } else {
        expected
            .iter()
            .map(|retained| session.window_need(retained.source))
            .max()
            .unwrap_or(0)
    };
    super::check_window(needed, limits.decoder_memory)
}

#[expect(
    clippy::too_many_arguments,
    reason = "the session's save call with its plan and budget in place of the destination and limits"
)]
fn save_planned(
    session: &RarSession,
    plan: Plan,
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    publication: Publication,
    budget: &WriteBudget,
    cancel: &CancellationToken,
    review: Option<&ReviewRewrite<'_>>,
    progress: &WorkProgressSink,
) -> Result<WrittenArchive, ArchiveError> {
    let mut reviewed = review
        .map(|_| plan.review(session, policy, edits, publication, cancel))
        .transpose()?;
    let Plan {
        target,
        existing,
        source,
        builder: mut writer,
        payloads,
        expected,
        comment,
        removed,
        ..
    } = plan;
    let reported_publication = match &existing {
        Some(existing) if existing.is_source() => Publication::ReplaceSource,
        _ => publication,
    };
    check_save_password(session, &expected, cancel, progress)?;
    // A copied file is not decoded, and the output gets a recovery record
    // of its own, so damage in the source must not pass into it unseen.
    let copy_check = check_copies(session, &expected, cancel, progress)?;

    let mut staging = StagingZip::new(&target)?;
    let file = staging.create_file()?;
    if let Some(existing) = &existing {
        existing.check_owner(&file.try_clone()?.into_std().metadata()?, &target)?;
    }
    let staged_path = staging.path();
    let directory = staged_path
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| ArchiveError::Io("the private save folder has no path".into()))?;
    progress.step(WorkPhase::Writing, 0, expected.len() as u64, 0);
    let watch = Arc::new(
        Watch::new(cancel, progress, expected.len())
            .keeping_reserve(SpaceWatch::new(&target.parent)?),
    );
    write(
        session,
        &mut writer,
        &payloads,
        &file,
        &directory,
        &watch,
        budget.meter(),
    )?;
    drop(writer);
    progress.step(
        WorkPhase::Writing,
        expected.len() as u64,
        expected.len() as u64,
        file.metadata()?.len(),
    );
    #[cfg(test)]
    if let Some(hook) = AFTER_WRITE.with(|slot| slot.borrow_mut().take()) {
        hook(&mut file.try_clone()?.into_std());
    }
    let mut warnings = carry_file_metadata(
        &file,
        &staged_path,
        &target,
        existing.as_ref(),
        (source.as_file(), &session.path),
    )?;
    // A new file starts private to its owner. A self-extracting archive
    // saved as one stays a program its owner can run, as its source was; a
    // replaced file keeps its own permissions.
    #[cfg(unix)]
    if existing.is_none() && session.start != 0 {
        use std::os::unix::fs::PermissionsExt;
        if source.as_file().metadata()?.permissions().mode() & 0o100 != 0 {
            file.try_clone()?
                .into_std()
                .set_permissions(std::fs::Permissions::from_mode(0o700))?;
        }
    }
    crate::durable::sync_all(&file)?;
    let bytes_written = file.metadata()?.len();
    // Taken after writing, through the handle written: see create_file.
    let written_identity = Handle::from_file(file.try_clone()?.into_std())?;
    // Bind approval to the stage that is verified, including metadata
    // changes that do not advance its modification time.
    let reviewed_stage = reviewed
        .as_ref()
        .map(|_| RewriteFileStamp::read(written_identity.as_file(), &staged_path))
        .transpose()?;
    drop(file);
    // No handle that wrote the stage stays open once the session below is
    // opened and stamped: see reopen_written.
    #[cfg(windows)]
    let identity = if reviewed_stage.is_some() {
        staging.seal_for_review(written_identity)?
    } else {
        staging.reopen_written(written_identity)?
    };
    #[cfg(not(windows))]
    let identity = staging.reopen_written(written_identity)?;

    staging.verify()?;
    let mut staged = staging.open_file()?;
    if Handle::from_file(staged.try_clone()?)? != identity {
        return Err(ArchiveError::DestinationChanged);
    }
    let all_crc32 = verify(
        &staged,
        &expected,
        comment.as_deref(),
        session,
        copy_check,
        budget.meter(),
        cancel,
        progress,
    )?;
    let stamp = SourceStamp::of(&staged)?;

    // Open the verified stage under its new name before publishing, so
    // nothing after publication can fail or be canceled. Entry IDs follow
    // the retained members, so each keeps its name choice.
    let mut new_policy = policy.clone();
    new_policy.entries.clear();
    for (id, retained) in expected.iter().enumerate() {
        if retained.renamed {
            if policy.archive.recovery {
                new_policy
                    .entries
                    .insert(id as EntryId, FilenameChoice::default());
            }
        } else if let Some(choice) = policy.entries.get(&(retained.source as EntryId)) {
            new_policy.entries.insert(id as EntryId, *choice);
        }
    }
    staged.rewind()?;
    // The archive starts where it was written and verified, after the
    // program of a self-extracting archive.
    let password = session.save_password();
    let open_written = |file: File, cancel: &CancellationToken| {
        RarProvider
            .open_at(
                ProviderSource {
                    meter: budget.meter().clone(),
                    ..ProviderSource::new(target.path.clone(), file)
                },
                &new_policy,
                // Reading the listing back is part of the save, which keeps
                // its own limits.
                &ArchiveLimits::user_started(),
                cancel,
                Some(session.start),
                password.as_ref(),
            )
            .map_err(|error| match error {
                ArchiveError::SourceChanged => ArchiveError::DestinationChanged,
                error => error,
            })
    };
    let opened = open_written(staged, cancel)?;
    if opened.contents.entries.len() != expected.len() {
        return Err(ArchiveError::DestinationChanged);
    }
    let descriptor = RarProvider.descriptor();
    let format = descriptor
        .variants
        .iter()
        .find(|variant| variant.id == opened.format)
        .cloned()
        .ok_or_else(|| ArchiveError::Unsupported("no descriptor for the written RAR".into()))?;
    let capabilities =
        ArchiveCapabilities::new(&descriptor, format).with_disabled(&opened.disabled);
    // Checked: a crash from here on, such as while the user reviews the
    // stage, leaves it for recovery.
    staging.mark_verified()?;

    if let Some((accept, reviewed)) = review.zip(reviewed.as_mut()) {
        cancel.check()?;
        staging.verify_file(&identity, &stamp)?;
        verify_reviewed_stage(&identity, &staged_path, reviewed_stage.as_ref())?;
        reviewed.report.file_metadata.stage_verified = true;
        reviewed
            .report
            .file_metadata
            .stage_warnings
            .clone_from(&warnings);
        accept(&reviewed.report)?;
    }
    #[cfg(test)]
    if let Some(hook) = BEFORE_PUBLISH.with(|slot| slot.borrow_mut().take()) {
        hook();
    }
    session.check_unchanged()?;
    staging.verify_file(&identity, &stamp)?;
    budget.check()?;
    if let Some(reviewed) = &reviewed {
        reviewed.file.verify(
            (source.as_file(), &session.path),
            &target,
            existing.as_ref(),
        )?;
        verify_reviewed_stage(&identity, &staged_path, reviewed_stage.as_ref())?;
    } else if let Some(existing) = &existing {
        existing.verify_unchanged(&target)?;
    }
    cancel.check()?;
    let opened = if existing.is_some() {
        staging.replace(&identity)?;
        opened
    } else {
        staging.publish(&identity)?;
        opened
    };
    warnings.extend(target.sync_parent().err().map(|error| {
        format!("the new archive is published, but flushing its folder entry failed: {error}")
    }));
    drop(staging);
    let renamed = expected.iter().filter(|retained| retained.renamed).count();
    let copied = expected
        .iter()
        .filter(|retained| retained.copied.is_some())
        .count();
    Ok(WrittenArchive {
        report: EditReport {
            destination: target.path.to_string_lossy().into_owned(),
            metadata_policy: Some(RAR_REWRITE_POLICY),
            publication: reported_publication,
            entries_removed: removed,
            entries_renamed: renamed,
            entries_converted: 0,
            folders_created: 0,
            archive_comment_changed: comment != session.comment,
            files_added: 0,
            files_replaced: 0,
            folders_added: 0,
            entries_copied: 0,
            entries_retained: expected.len(),
            encryption: None,
            bytes_written,
            retained_crc32_verified: all_crc32,
            retained_copied: if copy_check == CopyCheck::Decoded {
                0
            } else {
                copied
            },
            retained_unverified: if copy_check == CopyCheck::Unchecked {
                copied
            } else {
                0
            },
            source_revalidated: false,
            post_commit_warnings: warnings,
        },
        metadata_revision: opened.metadata_revision,
        contents: opened.contents,
        policy: new_policy,
        capabilities,
        session: opened.session,
    })
}

/// A test's look at the stage a save wrote, given the open stage file.
#[cfg(test)]
type StageHook = Box<dyn FnOnce(&mut File)>;

#[cfg(test)]
thread_local! {
    static BEFORE_PUBLISH: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    static AFTER_WRITE: RefCell<Option<StageHook>> = const { RefCell::new(None) };
}

/// Run `hook` on this thread with the stage the next save wrote, before
/// it reads the stage back.
#[cfg(test)]
pub(super) fn after_next_write(hook: impl FnOnce(&mut File) + 'static) {
    AFTER_WRITE.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
}

/// Run `hook` on this thread just before the next save checks the source
/// for the last time and publishes its stage.
#[cfg(test)]
pub(super) fn before_next_publish(hook: impl FnOnce() + 'static) {
    BEFORE_PUBLISH.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
}

/// The salt, iteration count and check value of a RAR 5 file's password,
/// when its encryption record has a check value.
fn password_check_value(file: ArchiveMemberRef<'_>) -> Option<([u8; 16], u8, [u8; 12])> {
    match file {
        ArchiveMemberRef::Rar50Plus(file) => file.encryption.as_ref().and_then(|encryption| {
            encryption
                .check_value
                .filter(|value| value[..8] != [0; 8])
                .map(|value| (encryption.salt, encryption.kdf_count, value))
        }),
        _ => None,
    }
}

/// Refuse a save, before anything is written, when the session's password
/// does not open every encrypted file the save keeps (#507). A RAR 5 file's
/// check value answers at once, each key derived once. A RAR 1.5 to 4 file
/// has none and is decoded and checked against its checksum: RAR draws a
/// salt for each password it encrypts with, so one file of each salt is
/// decoded for all the files sharing it, the smallest, or in a solid
/// archive the first, which decodes the least. A RAR 1.5 or 2.0 file has no
/// salt and is decoded itself. When no file opens, the password is wrong;
/// when some do, the archive has files under another password, which
/// ArcForge does not write again. An empty file decrypts nothing and is not
/// asked.
fn check_save_password(
    session: &RarSession,
    expected: &[Expected],
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<(), ArchiveError> {
    let encrypted: Vec<&Expected> = expected
        .iter()
        .filter(|planned| {
            let member = &session.members[planned.source];
            planned.kind == MemberKind::File
                && member.meta.is_encrypted
                && member.meta.unpacked_size > 0
        })
        .collect();
    if encrypted.is_empty() {
        return Ok(());
    }
    let Some(password) = session.save_password() else {
        return Err(ArchiveError::PasswordRequired {
            entry_id: Some(encrypted[0].source as EntryId),
        });
    };
    let refs: Vec<ArchiveMemberRef<'_>> = session.archive.member_refs().collect();
    let mut keys: Vec<(([u8; 16], u8), rars::crypto::rar50::Rar50Keys)> = Vec::new();
    let mut opened = false;
    let mut refused: Option<(usize, PasswordEvidence)> = None;
    let mut decode = HashSet::new();
    // Per RAR 1.5 to 4 salt, the file decoded for it and its size.
    let mut salted: Vec<([u8; 8], usize, u64)> = Vec::new();
    let solid = session.facts.solid;
    for planned in &encrypted {
        let file = refs.get(planned.source).copied();
        if let Some((salt, kdf, value)) = file.and_then(password_check_value) {
            let keys = derived_key(&mut keys, &password, (salt, kdf), cancel)?;
            if keys.check_password(&value).is_ok() {
                opened = true;
            } else if refused.is_none() {
                refused = Some((planned.source, PasswordEvidence::CheckValue));
            }
            continue;
        }
        let size = session.members[planned.source].meta.unpacked_size;
        match file {
            Some(ArchiveMemberRef::Rar15To40(header)) if let Some(salt) = header.salt => {
                match salted.iter_mut().find(|(known, ..)| *known == salt) {
                    Some(chosen) if !solid && size < chosen.2 => {
                        *chosen = (salt, planned.source, size);
                    }
                    Some(_) => {}
                    None => salted.push((salt, planned.source, size)),
                }
            }
            _ => {
                decode.insert(planned.source);
            }
        }
    }
    decode.extend(salted.iter().map(|&(_, index, _)| index));
    if !decode.is_empty() {
        let total = session.members.len() as u64;
        let token = ReadCancellation::from_flag(cancel.shared_flag());
        let solid = session.facts.solid;
        let next = std::cell::Cell::new(0usize);
        let mut decoded = Vec::new();
        let mut failed = Vec::new();
        let mut hard_error = false;
        let result = session.archive.extract_with_control_and_errors(
            with_password(
                ArchiveReadOptions::new()
                    .with_cancellation(&token)
                    .with_solid_skip_budget(u64::MAX)
                    .with_max_rar50_dictionary_bytes(DICTIONARY_MAX),
                Some(&password),
            ),
            |_member| {
                let index = next.get();
                next.set(index + 1);
                progress.step(WorkPhase::Checking, index as u64, total, 0);
                Ok(if decode.contains(&index) {
                    decoded.push(index);
                    ExtractionDecision::Extract(Box::new(io::sink()))
                } else {
                    ExtractionDecision::Skip
                })
            },
            |_member, error| {
                if matches!(
                    error.kind(),
                    rars::ErrorKind::Io
                        | rars::ErrorKind::Cancelled
                        | rars::ErrorKind::ResourceLimit
                ) {
                    hard_error = true;
                    return Ok(ExtractionErrorAction::Abort);
                }
                failed.push(next.get().saturating_sub(1));
                // In a solid archive what follows depends on the file that
                // failed, so it says nothing more.
                Ok(if solid {
                    ExtractionErrorAction::Abort
                } else {
                    ExtractionErrorAction::Continue
                })
            },
        );
        cancel.check()?;
        session.check_unchanged()?;
        if let Err(error) = &result {
            // A solid archive decodes the files it skips too, and rars
            // reports their failure without asking: it is the file read last.
            let undecoded = matches!(
                error.kind(),
                rars::ErrorKind::BadPassword | rars::ErrorKind::ChecksumMismatch
            );
            if hard_error || (failed.is_empty() && !undecoded) {
                return Err(rewrite_error(error));
            }
            if failed.is_empty() {
                failed.push(next.get().saturating_sub(1));
            }
        }
        let failed_set: HashSet<usize> = failed.iter().copied().collect();
        opened |= decoded.iter().any(|index| !failed_set.contains(index));
        if let Some(&index) = failed.first() {
            refused.get_or_insert((index, PasswordEvidence::Checksum));
        }
    }
    let Some((index, evidence)) = refused else {
        return Ok(());
    };
    if !opened {
        return Err(ArchiveError::WrongPassword {
            entry_id: Some(index as EntryId),
            evidence,
        });
    }
    let name = String::from_utf8_lossy(&session.members[index].meta.name);
    Err(ArchiveError::Unsupported(match evidence {
        PasswordEvidence::CheckValue => format!(
            "{name} has another password than the files the archive's password opens, and ArcForge saves an encrypted archive only when one password opens all its files"
        ),
        PasswordEvidence::Checksum => format!(
            "{name} does not decrypt with the password that opens the archive's other files: it has another password, or its data is damaged. ArcForge saves an encrypted archive only when one password opens all its files"
        ),
    }))
}

/// Check the files a save copies without decoding. When the source has a
/// recovery record, it is checked against the record first, in one
/// sequential read. Should the record find damage, every copied file is
/// decoded from the source and must match its checksum: one that does not
/// refuses the save, and the record can repair it first.
fn check_copies(
    session: &RarSession,
    expected: &[Expected],
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<CopyCheck, ArchiveError> {
    if !session.facts.recovery_record || expected.iter().all(|planned| planned.copied.is_none()) {
        return Ok(CopyCheck::Unchecked);
    }
    progress.step(WorkPhase::Checking, 0, session.members.len() as u64, 0);
    if recovery_record_finds_no_damage(session, cancel)? {
        return Ok(CopyCheck::RecoveryRecord);
    }
    decode_copies(session, expected, cancel, progress)?;
    Ok(CopyCheck::Decoded)
}

/// Whether the source's recovery record finds its data undamaged. The
/// repair runs into a sink; damage it cannot repair, or a record it cannot
/// read, counts as damage.
fn recovery_record_finds_no_damage(
    session: &RarSession,
    cancel: &CancellationToken,
) -> Result<bool, ArchiveError> {
    cancel.check()?;
    session.check_unchanged()?;
    let token = ReadCancellation::from_flag(cancel.shared_flag());
    let password = session.save_password();
    let options = with_password(
        ArchiveReadOptions::new().with_cancellation(&token),
        password.as_ref(),
    );
    let mut sink = io::sink();
    let report = match &session.archive {
        Archive::Rar50Plus(archive) => archive.repair_recovery_to_with_options(&mut sink, options),
        Archive::Rar15To40(archive) => {
            archive.repair_protect_head_to_with_options(&mut sink, options)
        }
        _ => return Ok(false),
    };
    cancel.check()?;
    session.check_unchanged()?;
    match report {
        Ok(report) => Ok(!report.data_repaired),
        Err(error) if error.kind() == rars::ErrorKind::Cancelled => Err(ArchiveError::Cancelled),
        Err(_) => Ok(false),
    }
}

/// Decode every file the save copies from the source, each checked against
/// its stored checksum, and refuse the save when one is damaged.
fn decode_copies(
    session: &RarSession,
    expected: &[Expected],
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<(), ArchiveError> {
    let total = session.members.len() as u64;
    let copied: HashSet<usize> = expected
        .iter()
        .filter(|planned| planned.copied.is_some())
        .map(|planned| planned.source)
        .collect();
    let token = ReadCancellation::from_flag(cancel.shared_flag());
    let password = session.save_password();
    let mut next = 0;
    let mut damaged: Option<Vec<u8>> = None;
    let result = session.archive.extract_with_control_and_errors(
        with_password(
            ArchiveReadOptions::new()
                .with_cancellation(&token)
                .with_solid_skip_budget(u64::MAX)
                .with_max_rar50_dictionary_bytes(DICTIONARY_MAX),
            password.as_ref(),
        ),
        |_member| {
            let index = next;
            next += 1;
            progress.step(WorkPhase::Checking, index as u64, total, 0);
            Ok(if copied.contains(&index) {
                ExtractionDecision::Extract(Box::new(io::sink()))
            } else {
                ExtractionDecision::Skip
            })
        },
        |member, _error| {
            damaged = Some(member.meta.name.clone());
            Ok(ExtractionErrorAction::Abort)
        },
    );
    cancel.check()?;
    if let Err(error) = result {
        if session.check_unchanged().is_err() || session.reopen().is_err() {
            return Err(ArchiveError::SourceChanged);
        }
        let name = damaged
            .as_deref()
            .map_or_else(|| "a file the save keeps".into(), String::from_utf8_lossy);
        return Err(match error.kind() {
            rars::ErrorKind::Cancelled => ArchiveError::Cancelled,
            rars::ErrorKind::Io => map_error(&error, None),
            rars::ErrorKind::ResourceLimit => ArchiveError::Unsupported(format!(
                "the recovery record finds damage in the source archive, and {name} cannot be decoded to check it; repair the archive with its recovery record first, then save: {error}"
            )),
            _ => ArchiveError::InvalidArchive(format!(
                "{name} is damaged in the source archive, and a save would copy the damage and protect it with a new recovery record; repair the archive with its recovery record first, then save: {error}"
            )),
        });
    }
    session.check_unchanged()?;
    Ok(())
}

/// Compare `length` bytes at `from` in `source` with those at `to` in
/// `stage`, in chunks.
fn same_bytes(
    (source, from): (&mut File, u64),
    (stage, to): (&mut File, u64),
    length: u64,
    meter: &ReadMeter,
    cancel: &CancellationToken,
) -> Result<bool, ArchiveError> {
    const CHUNK: usize = 64 << 10;
    source.seek(SeekFrom::Start(from))?;
    stage.seek(SeekFrom::Start(to))?;
    let (mut expected, mut found) = (vec![0; CHUNK], vec![0; CHUNK]);
    let mut remaining = length;
    while remaining > 0 {
        cancel.check()?;
        let count = usize::try_from(remaining).map_or(CHUNK, |left| left.min(CHUNK));
        source.read_exact(&mut expected[..count])?;
        if stage.read_exact(&mut found[..count]).is_err() || expected[..count] != found[..count] {
            return Ok(false);
        }
        meter.add(2 * count as u64);
        remaining -= count as u64;
    }
    Ok(true)
}

/// Copy the program in front of a self-extracting archive into the stage,
/// byte for byte, from the source as it was opened. rars writes the archive
/// after it, at the stage's position.
fn copy_program(
    session: &RarSession,
    output: &mut dyn Write,
    meter: &ReadMeter,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    if session.start == 0 {
        return Ok(());
    }
    cancel.check()?;
    let mut program = session.reopen()?.take(session.start);
    if io::copy(&mut program, output)? != session.start {
        return Err(ArchiveError::SourceChanged);
    }
    meter.add(session.start);
    cancel.check()
}

/// Check that the stage starts with the source's program, byte for byte.
fn verify_program(
    session: &RarSession,
    staged: &File,
    meter: &ReadMeter,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    const CHUNK: usize = 64 << 10;
    let changed = || {
        ArchiveError::InvalidArchive(
            "the written RAR archive does not keep the program in front of it".into(),
        )
    };
    let mut source = session.reopen()?;
    let mut stage = staged.try_clone()?;
    stage.rewind()?;
    let (mut expected, mut found) = (vec![0; CHUNK], vec![0; CHUNK]);
    let mut remaining = session.start;
    while remaining > 0 {
        cancel.check()?;
        let count = usize::try_from(remaining).map_or(CHUNK, |left| left.min(CHUNK));
        source.read_exact(&mut expected[..count])?;
        stage
            .read_exact(&mut found[..count])
            .map_err(|_| changed())?;
        if expected[..count] != found[..count] {
            return Err(changed());
        }
        meter.add(2 * count as u64);
        remaining -= count as u64;
    }
    Ok(())
}

/// Decode the retained payloads from the source and write the archive into
/// the stage, after the program of a self-extracting archive. The decoded
/// payloads wait in the private save folder until the writer takes them.
fn write(
    session: &RarSession,
    builder: &mut Builder,
    payloads: &[RewritePayload],
    file: &cap_std::fs::File,
    directory: &Path,
    watch: &Arc<Watch>,
    meter: &ReadMeter,
) -> Result<(), ArchiveError> {
    let cancel = &watch.cancel;
    let mut output = file.try_clone()?.into_std();
    copy_program(session, &mut SpaceChecked::new(&mut output), meter, cancel)?;
    let staging = RewriteStaging {
        directory: PathBuf::from(directory),
        max_staged_bytes: rars::rewrite_payload_bytes(payloads)
            .map_err(|error| map_error(&error, None))?,
    };
    // A spool goes beside the output, never into a small temporary file
    // system.
    let resources = WriterResources::default().with_temp_dir(directory);
    let token = ReadCancellation::from_flag(cancel.shared_flag());
    let password = session.save_password();
    let read = with_password(
        ArchiveReadOptions::new()
            .with_cancellation(&token)
            .with_solid_skip_budget(u64::MAX)
            .with_max_rar50_dictionary_bytes(DICTIONARY_MAX),
        password.as_ref(),
    );
    let written = session.archive.with_rewrite_payloads(
        &[],
        payloads,
        read,
        &staging,
        Some(Arc::clone(watch) as Arc<dyn WriteProgress>),
        builder,
        |builder| builder.write_to_file(&mut output, &resources, Some(&**watch)),
    );
    if let Some(error) = watch.shortage() {
        return Err(error);
    }
    cancel.check()?;
    written.map_err(|error| {
        // Opening reads only headers, so a damaged file in the source shows
        // first here, unless the source itself changed.
        if session.check_unchanged().is_err() || session.reopen().is_err() {
            return ArchiveError::SourceChanged;
        }
        match error.kind() {
            rars::ErrorKind::ChecksumMismatch | rars::ErrorKind::InvalidArchive => {
                ArchiveError::InvalidArchive(format!(
                    "a file the save keeps is damaged in the source archive, so it cannot be packed again; Test finds it: {error}"
                ))
            }
            rars::ErrorKind::WriterFailure | rars::ErrorKind::InvalidArgument => {
                ArchiveError::Io(format!("the RAR archive could not be written: {error}"))
            }
            _ => map_error(&error, None),
        }
    })?;
    output.flush()?;
    Ok(())
}

/// What one file decoded to.
#[derive(Default)]
struct Decoded {
    size: u64,
    hasher: Hasher,
}

struct DecodedWriter(Rc<RefCell<Decoded>>);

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

/// Read the stage with rars and compare it with the plan. Returns whether
/// every retained file was decoded and checked by its CRC32; a file with
/// only a BLAKE2sp is checked by that hash, which rars verifies while
/// decoding. A copied file is not decoded again: its header must say what
/// the source's said, its coding must be the source's and its packed bytes
/// must equal the source's, byte for byte; it counts as checked by its
/// CRC32 when `copy_check` decoded it from the source. The bytes it reads
/// of the stage and the source go to `meter`.
#[expect(
    clippy::too_many_arguments,
    reason = "the plan, the source and the save's meter, cancel and progress"
)]
fn verify(
    staged: &File,
    expected: &[Expected],
    comment: Option<&[u8]>,
    session: &RarSession,
    copy_check: CopyCheck,
    meter: &ReadMeter,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<bool, ArchiveError> {
    let total = expected.len() as u64;
    progress.step(WorkPhase::CheckingWritten, 0, total, 0);
    let source = &session.facts;
    let mismatch =
        |what: String| ArchiveError::InvalidArchive(format!("the written RAR archive {what}"));
    verify_program(session, staged, meter, cancel)?;
    let token = ReadCancellation::from_flag(cancel.shared_flag());
    let password = session.save_password();
    // The archive must start right after the program, if there is one.
    let archive = parse_at(
        staged,
        session.start,
        &meter.counter(),
        with_password(
            ArchiveReadOptions::new().with_cancellation(&token),
            password.as_ref(),
        ),
        &crate::archive::OpenProgressSink::default(),
    )
    .map_err(|error| match map_error(&error, None) {
        ArchiveError::InvalidArchive(message) => mismatch(format!("cannot be read: {message}")),
        other => other,
    })?;
    let members: Vec<ArchiveMember> = archive.members().collect();
    if archive.is_volume() || members.len() != expected.len() {
        return Err(mismatch(format!(
            "has {} entries instead of {}",
            members.len(),
            expected.len()
        )));
    }
    let facts = ArchiveFacts::of(&archive, &members, CommentRead::Read);
    if facts.version != source.version
        || facts.solid != source.solid
        || facts.recovery_record != source.recovery_record
        || facts.locked
        || facts.headers_encrypted != source.headers_encrypted
        || archive.sfx_offset() != 0
    {
        return Err(mismatch(
            "does not keep the archive's version, solid mode, recovery record or header encryption"
                .into(),
        ));
    }
    let written_comment = archive
        .comment(password.as_ref().map(ArchivePassword::expose))
        .map_err(|error| map_error(&error, None))?
        .map(|mut text| {
            while text.last() == Some(&0) {
                text.pop();
            }
            text
        });
    if written_comment.as_deref() != comment {
        return Err(mismatch("does not hold the planned comment".into()));
    }
    // RAR 5 encrypts the comment's data behind encrypted headers, and
    // where the source's was encrypted; RAR 1.5 to 4 hides it in the
    // encrypted headers themselves.
    if matches!(archive, Archive::Rar50Plus(_))
        && comment.is_some()
        && comment_data_encrypted(&archive) != session.comment_should_be_encrypted()
    {
        return Err(mismatch(
            "does not keep the comment encrypted or in the clear as the source has it".into(),
        ));
    }
    verify_quick_open(staged, session, &archive, password.as_ref(), meter)
        .map_err(|what| mismatch(what.into()))?;
    let source_refs: Vec<ArchiveMemberRef<'_>> = session.archive.member_refs().collect();
    let written_refs: Vec<ArchiveMemberRef<'_>> = archive.member_refs().collect();
    if source_refs.len() != session.members.len() || written_refs.len() != members.len() {
        return Err(mismatch(
            "lists its entries differently than rars reads them".into(),
        ));
    }
    // The packed bytes of each copied file, as ranges of the source and the
    // stage, compared once rars has finished reading the stage.
    let mut copies = Vec::new();
    let mut all_crc32 = true;
    let mut written_keys: Vec<(([u8; 16], u8), rars::crypto::rar50::Rar50Keys)> = Vec::new();
    for ((member, planned), written) in members.iter().zip(expected).zip(&written_refs) {
        cancel.check()?;
        let name = String::from_utf8_lossy(&planned.name);
        let kind = member_kind(member);
        if member.meta.name != planned.name
            || kind != planned.kind
            || member.meta.unpacked_size != planned.size
            || member.meta.file_attr != planned.attributes
            || member.meta.host_os != planned.host_os
            || member.meta.stored_modification_time() != planned.modified
        {
            return Err(mismatch(format!("does not list {name} as planned")));
        }
        // Each file keeps its encryption: an encrypted one stays encrypted
        // and a plain one stays plain.
        if kind == MemberKind::File
            && member.meta.is_encrypted != session.members[planned.source].meta.is_encrypted
        {
            return Err(mismatch(format!("does not keep the encryption of {name}")));
        }
        // A file packed again gets a key of its own. Where the source's
        // checksums are MACs, the decoded data is compared with them below.
        // Where they are not, they must equal the written checksums, MACed
        // first when those are MACs: behind encrypted headers rars writes
        // them plain, as RAR 7 does (#505), and MACs them elsewhere.
        let own_macs = planned.mac.is_some();
        let written_key = match (&password, checksum_mac_key(*written)) {
            (Some(password), Some(key)) if planned.copied.is_none() && !own_macs => {
                Some(derived_key(&mut written_keys, password, key, cancel)?)
            }
            _ => None,
        };
        let expected_blake2 = match &written_key {
            Some(keys) => planned.blake2.map(|hash| keys.mac_hash32(hash)),
            None => planned.blake2,
        };
        let expected_crc32 = match &written_key {
            Some(keys) => planned.crc32.map(|crc32| keys.mac_crc32(crc32)),
            None => planned.crc32,
        };
        if !own_macs && expected_blake2.is_some() && member_blake2(member) != expected_blake2 {
            return Err(mismatch(format!("does not keep the BLAKE2sp of {name}")));
        }
        if !own_macs && expected_crc32.is_some() && member_crc32(member) != expected_crc32 {
            // rars checked the data against its BLAKE2sp, so a CRC32 that
            // differs is the source's own.
            if planned.blake2.is_some() && member_crc32(member).is_some() {
                return Err(ArchiveError::InvalidArchive(format!(
                    "the source records a CRC32 for {name} that its BLAKE2sp-checked data does not have, and a save would change it"
                )));
            }
            return Err(mismatch(format!("does not keep the CRC32 of {name}")));
        }
        if let Some(packing) = &planned.copied {
            let source = source_refs[planned.source];
            if Packing::of(member) != *packing || Coding::of(*written) != Coding::of(source) {
                return Err(mismatch(format!(
                    "does not keep how {name} is packed as it was"
                )));
            }
            copies.push((&planned.name, source.packed_range(), written.packed_range()));
        }
        let copy_unchecked = planned.copied.is_some() && copy_check != CopyCheck::Decoded;
        if kind == MemberKind::File && (planned.crc32.is_none() || copy_unchecked) {
            all_crc32 = false;
        }
    }

    // Decode every file packed again. rars checks each against the checksum
    // the stage records; the size and CRC32 are compared with the source's
    // here. A copied file is skipped, which in a non-solid archive reads
    // nothing of it.
    let finish = |index: usize, decoded: Decoded| -> Result<(), ArchiveError> {
        let planned = &expected[index];
        let crc32 = decoded.hasher.finalize();
        let crc32 = match &planned.mac {
            Some(keys) => keys.mac_crc32(crc32),
            None => crc32,
        };
        if decoded.size != planned.size || planned.crc32.is_some_and(|planned| planned != crc32) {
            return Err(mismatch(format!(
                "does not decode {} to the source's data",
                String::from_utf8_lossy(&planned.name)
            )));
        }
        Ok(())
    };
    let pending = Rc::new(RefCell::new(Decoded::default()));
    // The file being decoded, finished when the next member starts.
    let mut decoding: Option<usize> = None;
    let mut next = 0;
    let mut checked_bytes = 0_u64;
    let mut failure: Option<ArchiveError> = None;
    let result = archive.extract_with_control_and_errors(
        with_password(
            ArchiveReadOptions::new()
                .with_cancellation(&token)
                .with_solid_skip_budget(u64::MAX)
                .with_max_rar50_dictionary_bytes(DICTIONARY_MAX),
            password.as_ref(),
        ),
        |member| {
            if let Some(index) = decoding.take()
                && let Err(error) = finish(index, std::mem::take(&mut *pending.borrow_mut()))
            {
                failure.get_or_insert(error);
                return Ok(ExtractionDecision::Stop);
            }
            let index = next;
            next += 1;
            progress.step(
                WorkPhase::CheckingWritten,
                index as u64,
                total,
                checked_bytes,
            );
            checked_bytes = checked_bytes.saturating_add(expected[index].size);
            if member_kind(member) != MemberKind::File || expected[index].copied.is_some() {
                return Ok(ExtractionDecision::Skip);
            }
            decoding = Some(index);
            Ok(ExtractionDecision::Extract(Box::new(DecodedWriter(
                Rc::clone(&pending),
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
    if let Some(index) = decoding {
        finish(index, std::mem::take(&mut *pending.borrow_mut()))?;
    }
    if next != expected.len() {
        return Err(mismatch("ends before its last entry".into()));
    }
    progress.step(WorkPhase::CheckingWritten, total, total, checked_bytes);
    // Both archives start after the program of a self-extracting archive.
    let (mut source_file, mut stage_file) = (session.reopen()?, staged.try_clone()?);
    let at = |offset: u64| {
        session
            .start
            .checked_add(offset)
            .ok_or_else(|| ArchiveError::LimitExceeded("a RAR offset is too large".into()))
    };
    for (name, from, to) in copies {
        let length = from.end.saturating_sub(from.start);
        if to.end.saturating_sub(to.start) != length
            || !same_bytes(
                (&mut source_file, at(from.start)?),
                (&mut stage_file, at(to.start)?),
                length,
                meter,
                cancel,
            )?
        {
            return Err(mismatch(format!(
                "does not keep the packed data of {} as it was",
                String::from_utf8_lossy(name)
            )));
        }
    }
    Ok(all_crc32)
}

/// Check the written quick-open record: it is there when the source had one
/// and only then, each record repeats a header as the stage holds it, and
/// every file header is among them. Behind encrypted headers its data is
/// encrypted under the archive's password. Returns what is wrong. The bytes
/// it reads go to `meter`.
fn verify_quick_open(
    staged: &File,
    session: &RarSession,
    archive: &Archive,
    password: Option<&ArchivePassword>,
    meter: &ReadMeter,
) -> Result<(), &'static str> {
    let (Archive::Rar50Plus(source), Archive::Rar50Plus(written)) = (&session.archive, archive)
    else {
        return Ok(());
    };
    let had = source.services().any(|service| service.name == b"QO");
    let service = match written.services().find(|service| service.name == b"QO") {
        None if had => return Err("does not keep the quick-open record"),
        None => return Ok(()),
        Some(_) if !had => return Err("has a quick-open record its source does not"),
        Some(service) => service,
    };
    let unreadable = "has a quick-open record that cannot be read";
    let mut stage = staged.try_clone().map_err(|_| unreadable)?;
    let mut read = |offset: usize, length: usize| -> Result<Vec<u8>, &'static str> {
        let at = u64::try_from(offset)
            .ok()
            .and_then(|offset| session.start.checked_add(offset))
            .ok_or(unreadable)?;
        let mut bytes = vec![0; length];
        stage.seek(SeekFrom::Start(at)).map_err(|_| unreadable)?;
        stage.read_exact(&mut bytes).map_err(|_| unreadable)?;
        meter.add(length as u64);
        Ok(bytes)
    };
    let range = &service.block.data_range;
    let mut data = read(range.start, range.end.saturating_sub(range.start))?;
    if service.encrypted {
        let (Some(encryption), Some(password)) = (&service.encryption, password) else {
            return Err(unreadable);
        };
        let keys = rars::crypto::rar50::Rar50Keys::derive(
            password.expose(),
            encryption.salt,
            encryption.kdf_count,
        )
        .map_err(|_| unreadable)?;
        rars::crypto::rar50::Rar50Cipher::new(keys.key, encryption.iv)
            .decrypt_in_place(&mut data)
            .map_err(|_| unreadable)?;
    } else if password.is_some() {
        return Err("writes the quick-open record in the clear behind encrypted headers");
    }
    let vint = |at: &mut usize| -> Result<usize, &'static str> {
        let mut value = 0_u64;
        for shift in (0..64).step_by(7) {
            let byte = *data.get(*at).ok_or(unreadable)?;
            *at += 1;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return usize::try_from(value).map_err(|_| unreadable);
            }
        }
        Err(unreadable)
    };
    let mut repeated = BTreeMap::new();
    let mut next = 0;
    // Encrypted data ends with zeros up to the cipher block.
    while data[next..].iter().any(|&byte| byte != 0) {
        let crc = data
            .get(next..next + 4)
            .and_then(|bytes| bytes.try_into().ok())
            .map(u32::from_le_bytes)
            .ok_or(unreadable)?;
        let mut at = next + 4;
        let end = vint(&mut at)?.checked_add(at).ok_or(unreadable)?;
        let body = data.get(next + 4..end).ok_or(unreadable)?;
        if crc32fast::hash(body) != crc || vint(&mut at)? != 0 {
            return Err(unreadable);
        }
        let header_at = service
            .block
            .offset
            .checked_sub(vint(&mut at)?)
            .ok_or(unreadable)?;
        let length = vint(&mut at)?;
        if at.checked_add(length) != Some(end) {
            return Err(unreadable);
        }
        if read(header_at, length)? != data[at..end] {
            return Err("has a quick-open record that does not repeat a header as written");
        }
        repeated.insert(header_at, length);
        next = end;
    }
    if written.files().any(|file| {
        repeated.get(&file.block.offset)
            != Some(
                &file
                    .block
                    .data_range
                    .start
                    .saturating_sub(file.block.offset),
            )
    }) {
        return Err("has a quick-open record that leaves out a file");
    }
    Ok(())
}

#[cfg(test)]
mod watch_tests {
    use std::sync::Mutex;

    use super::*;
    use crate::archive::WorkProgress;

    #[test]
    fn watch_counts_packed_entries_and_written_bytes() {
        let seen = Arc::new(Mutex::new(Vec::<WorkProgress>::new()));
        let sink = {
            let seen = Arc::clone(&seen);
            // A slow receiver sees every report, since each comes later than
            // the sink's interval after the last one.
            WorkProgressSink::new(move |sample| {
                seen.lock().unwrap().push(sample);
                std::thread::sleep(std::time::Duration::from_millis(110));
            })
        };
        let watch = Watch::new(&CancellationToken::new(), &sink, 2);
        let finished = |index| WriteProgressEvent::EntryFinished {
            operation: WriteOperation::Compression,
            index,
            total_entries: 2,
            name: b"a",
            input_bytes: 1,
        };
        watch.report(finished(1));
        // Staging decodes a source payload; it is not an entry written.
        watch.report(WriteProgressEvent::EntryFinished {
            operation: WriteOperation::Staging,
            index: 0,
            total_entries: 2,
            name: b"b",
            input_bytes: 1,
        });
        watch.report(WriteProgressEvent::BytesWritten {
            completed_bytes: 300,
        });
        watch.report(finished(0));
        watch.report(WriteProgressEvent::Advanced {
            operation: WriteOperation::Emission,
            completed_bytes: 200,
            total_bytes: 400,
            pass: 1,
        });
        let seen = seen.lock().unwrap();
        let steps: Vec<_> = seen
            .iter()
            .map(|sample| (sample.phase, sample.done, sample.total, sample.bytes))
            .collect();
        assert_eq!(
            steps,
            [
                (WorkPhase::Writing, 1, 2, 0),
                (WorkPhase::Writing, 1, 2, 300),
                (WorkPhase::Writing, 2, 2, 300),
                // Bytes never go back.
                (WorkPhase::Writing, 2, 2, 300),
            ]
        );
        let cancel = CancellationToken::new();
        let watch = Watch::new(&cancel, &WorkProgressSink::default(), 1);
        assert!(!watch.is_cancelled());
        cancel.cancel();
        assert!(watch.is_cancelled());
    }
}
