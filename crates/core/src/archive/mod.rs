//! Archive snapshots and operations shared by the GUI and standalone CLI.

#[cfg(not(arcforge_variant = "unpacker-free"))]
mod ace;
mod apple_double;
mod apple_double_index;
mod apple_double_inspect;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod arc;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod arj;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod asar;
pub mod backends;
#[cfg_attr(arcforge_variant = "unpacker-free", path = "cab/absent.rs")]
pub mod cab;
mod capabilities;
mod change_warning;
mod checksums;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod chm;
mod clock;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod code_page;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod compound;
#[cfg(test)]
mod conformance;
mod container;
mod conversion;
mod creation;
pub mod credentials;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod derived;
mod destination;
mod diagnosis;
mod direct_mode;
mod editing;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod engines;
mod extraction;
mod filename_decisions;
mod filename_profiles;
mod filter;
mod folder;
pub mod folder_index;
pub mod folder_volume;
mod free_space;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod games;
mod input_extras;
mod inputs;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod installers;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod installshield;
mod integrity;
#[cfg(test)]
mod interrupted_writer;
mod inventory;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod lha;
mod listing;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod lzfu;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod lzo;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod mc_tree;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod members;
pub mod memory;
mod message_export;
mod metadata_policy;
mod names;
mod native_names;
pub mod nesting;
#[cfg(test)]
mod nesting_tests;
mod network_flush;
#[cfg(unix)]
mod network_times;
mod open_progress;
#[cfg(test)]
mod open_progress_measure;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod outlook;
#[cfg_attr(arcforge_variant = "unpacker-free", path = "package/absent.rs")]
pub mod package;
pub mod passphrase;
mod password;
mod placement;
mod portable_cleanup;
mod positioned;
pub mod post_action;
pub mod preset;
mod preview_range;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod views;
pub use folder::assume_files_only;
pub use preview_range::{
    EntryPreviewPage, EntryPreviewRange, EntryPreviewReader, EntryPreviewWindow,
    PREVIEW_WINDOW_BYTES, PreviewRangeIntegrity,
};
mod preview_spool;
pub use preview_spool::prepare_entry_preview_range;
#[cfg(target_os = "macos")]
pub use preview_spool::{VerifiedPdfFile, prepare_verified_pdf_file};
mod preview_host;
mod preview_model;
#[cfg(test)]
mod preview_spool_research;
// The free edition only looks for the signature of a Windows program.
#[cfg_attr(arcforge_variant = "unpacker-free", allow(dead_code))]
mod program;
mod provider;
#[cfg_attr(arcforge_variant = "unpacker-free", path = "rar/absent.rs")]
pub mod rar;
mod recovery;
mod registry;
mod relocation;
#[cfg(target_os = "macos")]
mod retained;
#[cfg(target_os = "macos")]
pub use retained::RetainedOutputs;
mod rewrite_metadata;
#[cfg_attr(arcforge_variant = "unpacker-free", path = "self_extracting/absent.rs")]
mod self_extracting;
#[cfg_attr(arcforge_variant = "unpacker-free", path = "sevenz/absent.rs")]
pub mod sevenz;
#[cfg(target_os = "macos")]
mod sharing;
pub mod source;
mod source_files;
mod split_join;
mod stamp;
pub mod stream;
pub mod support;
pub mod tar;
pub mod temporary;
mod unread_images;
mod utf8;
#[cfg_attr(arcforge_variant = "unpacker-free", path = "wim/absent.rs")]
pub mod wim;
mod work_progress;
mod write_budget;
mod zip_metadata;

#[cfg(test)]
mod provider_tests;
#[cfg(test)]
#[path = "../../../../tests/support/zip_method_corpus.rs"]
mod zip_method_corpus;

pub use apple_double::{
    AppleDoubleAction, AppleDoubleChoice, AppleDoubleItem, AppleDoubleOf, AppleDoubleOutcome,
    AppleDoubleResult, AppleDoubleSkip, AppleDoubleSummary, AttributeSize, NotAppliedMetadata,
};
pub use apple_double_index::{
    AppleDoubleContent, AppleDoubleLayout, AppleDoubleMember, AppleDoubleTarget,
    SEQUESTERED_FOLDER, apple_double_describes, check_apple_double, read_apple_double,
};
pub use apple_double_inspect::{
    AppleDoubleInspection, AttributeView, ByteSpan, FinderField, FinderInfoView, PlistValue,
    RecordView, ValueView, inspect_apple_double, label_color, plist_date, read_plist,
    text_of as apple_double_text, utc_time, write_value as write_apple_double_value,
};
pub use capabilities::*;
pub use change_warning::ChangeWarning;
pub use checksums::{
    ChecksumCheck, ChecksumCheckError, ChecksumChecks, ChecksumList, ChecksumListError,
    ChecksumListFile, ChecksumReport, ChecksumResult, ChecksumRun, ChecksumSummary, ListedChecksum,
    check_checksums, checksum_list, list_line, parse_checksum_list, verify_checksums,
};
pub use clock::local_zone;
pub use container::*;
pub use conversion::*;
pub use creation::*;
pub use diagnosis::{OpenDiagnosis, OpenFailure, diagnose_open, diagnose_opened, diagnose_source};
pub use direct_mode::DirectMode;
pub use editing::{
    ArchiveEdits, CopyPlan, MAX_ARCHIVE_COMMENT_BYTES, MAX_RAR_COMMENT_BYTES,
    MAX_RAR15_COMMENT_BYTES, MAX_ZIP_COMMENT_BYTES, NewFolders, PathPlan, RenameTarget, Renames,
    check_new_folders, check_staged_files, copy_name, plan_copy, plan_move, plan_new_folder,
    plan_rename, plan_rename_with_edits, project_names, validate_archive_comment,
};
pub use editing::{
    ArchiveEdits as ZipEdits, RenameTarget as ZipRenameTarget, Renames as ZipRenames,
    plan_rename as plan_zip_rename, project_names as project_zip_names,
};
pub use extraction::*;
pub use filename_decisions::*;
pub use filename_profiles::*;
pub use filter::*;
#[cfg(target_os = "macos")]
pub(crate) use folder::may_save;
#[cfg(target_os = "macos")]
pub use free_space::{ExtractionSpace, extraction_space};
pub use free_space::{FREE_SPACE_RESERVE, check_room_in};
pub use input_extras::InputExtras;
pub use inputs::{
    ArchiveItem, ChangedInputs, InputAction, InputLimits, InputNames, InputPlan, InputRequest,
    InputSkip, KeepReason, LinkWarning, MAX_CLASSIC_FILE_BYTES, NO_STAGED_FILES, NewArchiveInputs,
    PlanSummary, PlannedInput, PlannedLink, StagedFiles, StagedInput, UpdateMode,
    plan_filtered_archive_inputs, plan_inputs, plan_named_inputs, plan_new_archive_inputs,
};
pub use integrity::{
    EntryVerdict, IntegrityMode, TestOutcome, TestProgress, TestReport, TestedEntry, test_archive,
    test_opened_archive,
};
pub use inventory::{InventoryError, write_archive_inventory};
pub use listing::*;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub use mc_tree::McArchiveTree;
pub use memory::{DecoderMemory, MemoryLimit};
pub use message_export::{
    MessageExportReport, MessageFiles, REBUILT, RebuiltMessage, UnreadMessage, message_files,
};
pub use metadata_policy::*;
use names::Quoted;
pub use names::*;
pub use open_progress::{OpenEstimate, OpenPhase, OpenProgress, OpenProgressSink, TimeLeft};
pub use password::{
    ArchivePassword, PasswordChange, PasswordEvidence, PasswordInputError, PasswordStatus,
};
pub use placement::{BlockReason, ConflictChoice, ExistingKind, SkipReason};
pub use portable_cleanup::*;
pub use positioned::{
    CacheLimits, DecodedCache, FolderReadProgress, FolderReaders, FolderStream, FolderStreams,
    PositionedMember, PositionedReads, ProtectedFolderReads, StreamOutput, StreamWindow,
};
pub use preview_host::*;
pub use preview_model::*;
pub use provider::{
    AddZipEntryError, DownloadMark, NewZipEntry, WrittenZipEntry, ZipEntries, ZipEntriesSummary,
};
pub use recovery::{RECOVERED, RECOVERED_FORMAT, scan_entries, scan_entries_with_progress};
pub use registry::*;
pub use registry::{
    save_archive_copy as save_zip_edits, save_without_entries as save_zip_without_entries,
};
pub use relocation::{MovedFile, move_file};
pub use rewrite_metadata::*;
#[cfg(target_os = "macos")]
pub use sharing::SavedArchiveFile;
pub use source::{
    Detection, FileState, HostReader, HostStamp, HostStream, Interpretation, OpenRequest,
    SidecarPolicy, SidecarReference, SourceLocation, TraversalBudget, TraversalLimits,
};
pub use split_join::{SplitReport, join_parts, split_file};
pub use utf8::*;
pub use work_progress::{WorkPhase, WorkProgress, WorkProgressSink};
pub use zip_metadata::{
    ZipInputMetadata, ZipInputPermissions, ZipInputTime, ZipReplacementMetadata,
    ZipReplacementPermissions,
};

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Serialize;

/// Provider record ordinal, scoped to one `ArchiveSnapshot::id`.
pub type EntryId = u64;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
    Special,
}

/// Whether an entry whose Unix mode says that it is a pipe, a device or a
/// socket is a file, because it has data. zip and 7-Zip record the type of
/// their input when they read it from a pipe or a terminal, and the real
/// ones have no data.
pub(in crate::archive) const fn data_of_input(mode: u32, size: u64) -> bool {
    size > 0
        && matches!(
            mode & 0o170_000,
            0o010_000 | 0o020_000 | 0o060_000 | 0o140_000
        )
}

#[derive(Clone, Debug, Serialize)]
pub struct ArchiveEntry {
    pub id: EntryId,
    pub name: NameResolution,
    pub raw_name_hex: String,
    pub raw_extra_hex: String,
    pub raw_comment_hex: String,
    pub flags: u16,
    pub raw_local_name_hex: String,
    pub raw_local_extra_hex: String,
    pub local_flags: u16,
    pub compressed_size: u64,
    pub size: u64,
    pub compression_method: u16,
    pub crc32: u32,
    pub kind: EntryKind,
    /// Original nonzero high 16 bits of central external attributes. No
    /// permissions, including privileged bits, are applied during streaming.
    pub unix_mode: Option<u32>,
    /// Permission bits from a central header whose creator uses Unix modes.
    #[serde(skip)]
    pub posix_permissions: Option<u32>,
    pub is_directory: bool,
    pub encrypted: bool,
    pub local_header_offset: u64,
    pub modified: Option<String>,
    /// The modification time in a form that can be compared.
    pub modified_time: ModifiedTime,
    pub warnings: Vec<String>,
    /// What the provider recorded, provider-neutrally. The ZIP-shaped
    /// fields above are zero where this says a value is unknown.
    pub container: EntryFacts,
    /// What a link entry refers to, when the provider can say. Extraction
    /// creates a symbolic link only for an entry that has this, and writes
    /// a hard link or a copy after the entry it names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<EntryLink>,
}

/// What a link entry refers to.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EntryLink {
    /// A symbolic link or a Windows junction, an entry of kind `Symlink`.
    Symbolic {
        /// The target as stored, with `/` between its components, or
        /// `None` when the target is the entry's data (a ZIP or RAR 4
        /// link), which extraction reads with `verify_entry`.
        target: Option<String>,
        /// Whether the target is a folder, when the archive records it.
        directory: Option<bool>,
        /// Stored as a Windows junction.
        junction: bool,
    },
    /// A hard link to an earlier entry, an entry of kind `File` whose data
    /// is that entry's.
    HardLink { source: EntryId },
    /// A copy of an earlier entry, an entry of kind `File` stored without
    /// data of its own (`rar -oi`).
    Copy { source: EntryId },
}

/// An entry's modification time as the archive records it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct ModifiedTime {
    /// Seconds since the Unix epoch, from an NTFS (0x000a) or extended
    /// (0x5455) timestamp, which are in UTC.
    pub utc_seconds: Option<i64>,
    /// The MS-DOS date and time read as if they were UTC: seconds since
    /// 1970-01-01 00:00 in the creator's time zone, which the archive does
    /// not record, in steps of two seconds.
    pub dos_seconds: Option<i64>,
}

impl ModifiedTime {
    /// The recorded moment on the clock of `zone`. `None` for an MS-DOS
    /// time: it already is a clock time, of a zone the archive does not
    /// record, so nothing can convert it.
    pub fn in_zone(self, zone: &jiff::tz::TimeZone) -> Option<String> {
        let moment = jiff::Timestamp::from_second(self.utc_seconds?).ok()?;
        Some(
            zone.to_datetime(moment)
                .strftime("%Y-%m-%d %H:%M:%S")
                .to_string(),
        )
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ArchiveSnapshot {
    pub id: String,
    /// SHA-256 binding source length, central-directory/footer bytes and every
    /// original local header/name/extra field. Reproducible; not a payload hash.
    pub metadata_revision: String,
    pub source: String,
    pub entries: Vec<ArchiveEntry>,
    /// Sum of compressed entry sizes, not the source file's length.
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub comment_hex: String,
    pub warnings: Vec<String>,
    pub policy: FilenamePolicy,
    capabilities: ArchiveCapabilities,
    /// Where the archive was read from: the selected file and each layer
    /// down to this archive, with how each was read (#53). `None` for the
    /// copy a save wrote and for a recovered listing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<SourceLocation>,
    /// What an extraction has to say about the archive itself, although its
    /// session does not know it.
    #[serde(skip)]
    cautions: Vec<String>,
    /// How many files the archive was joined from before its provider read it.
    #[serde(skip)]
    volumes: Option<u32>,
    /// See [`ArchiveSnapshot::folder_refused`].
    #[serde(skip)]
    folder_refused: bool,
    #[serde(skip)]
    path: PathBuf,
    #[serde(skip)]
    session: Arc<dyn ArchiveSession>,
    /// The source the session reads, kept alive with the snapshot, and
    /// whether operations check it first: they do for a private copy, which
    /// the provider cannot relate to the file the user selected.
    #[serde(skip)]
    origin: Option<Origin>,
    /// Which members are AppleDouble files, built when first asked, and
    /// what reading them found.
    #[serde(skip)]
    apple_double_state: apple_double_index::AppleDoubleState,
}

#[derive(Clone, Debug)]
struct Origin {
    source: Arc<dyn source::ReadSource>,
    checked: bool,
    nested_copy_capabilities: Option<ArchiveCapabilities>,
    /// The place in the traversal's count of the handle the provider
    /// reopened, held while any view of the document can use it.
    _held: Option<Arc<source::HeldHandle>>,
    /// Bytes of files the whole open read, with the opens of the archives
    /// this one is inside.
    opened_read: Option<u64>,
    /// Bytes the open read that no budget was charged for, such as the
    /// copy of a split's parts under an open's default limits (#84);
    /// `opened_read` includes them.
    uncharged_read: u64,
    /// The files that the archives this one is inside are read from.
    outer: Option<Arc<source_files::SourceFiles>>,
}

fn check_origin(origin: Option<&Origin>) -> Result<(), ArchiveError> {
    match origin {
        Some(origin) if origin.checked => origin.source.check_unchanged(),
        _ => Ok(()),
    }
}

impl ArchiveSnapshot {
    fn from_parts(
        id: String,
        path: PathBuf,
        metadata_revision: String,
        contents: ArchiveContents,
        policy: FilenamePolicy,
        capabilities: ArchiveCapabilities,
        session: Arc<dyn ArchiveSession>,
    ) -> Self {
        let ArchiveContents {
            entries,
            compressed_size,
            uncompressed_size,
            comment_hex,
            warnings,
        } = contents;
        Self {
            id,
            metadata_revision,
            source: path.to_string_lossy().into_owned(),
            entries,
            compressed_size,
            uncompressed_size,
            comment_hex,
            warnings,
            policy,
            capabilities,
            location: None,
            cautions: Vec::new(),
            volumes: None,
            folder_refused: false,
            path,
            session,
            origin: None,
            apple_double_state: apple_double_index::AppleDoubleState::default(),
        }
    }

    /// The warnings about this archive: all but the notes that every archive
    /// of its format has.
    pub fn own_warnings(&self) -> impl Iterator<Item = &str> {
        self.warnings
            .iter()
            .map(String::as_str)
            .filter(|warning| !provider::ZIP_NOTES.contains(warning))
    }

    /// This archive with other `entries`, which stand for the same ones.
    fn with_entries(&self, entries: Vec<ArchiveEntry>) -> Self {
        Self {
            id: self.id.clone(),
            metadata_revision: self.metadata_revision.clone(),
            source: self.source.clone(),
            entries,
            compressed_size: self.compressed_size,
            uncompressed_size: self.uncompressed_size,
            comment_hex: self.comment_hex.clone(),
            warnings: self.warnings.clone(),
            policy: self.policy.clone(),
            capabilities: self.capabilities.clone(),
            location: self.location.clone(),
            cautions: self.cautions.clone(),
            volumes: self.volumes,
            folder_refused: self.folder_refused,
            path: self.path.clone(),
            session: Arc::clone(&self.session),
            origin: self.origin.clone(),
            apple_double_state: self.apple_double_state.clone(),
        }
    }

    /// Warn of `caution` in the list and in the report of an extraction.
    fn add_caution(&mut self, caution: String) {
        self.warnings.push(caution.clone());
        self.cautions.push(caution);
    }

    /// Take over what the archives around this one have to say about their
    /// data, which this one is made of. `parent` is the next one.
    fn with_notes_of(mut self, parent: &Self) -> Self {
        let layer = parent.location.as_ref().map_or_else(
            || parent.source.clone(),
            |location| location.nesting_path(" › "),
        );
        let mut own = parent.session.cautions();
        own.extend(parent.session.found_while_reading());
        let own = own.into_iter().map(|note| format!("In “{layer}”: {note}"));
        for note in parent.cautions.iter().cloned().chain(own) {
            if !self.cautions.contains(&note) {
                self.add_caution(note);
            }
        }
        self
    }

    /// This snapshot read from `origin` at `location`.
    fn with_origin(
        mut self,
        location: SourceLocation,
        origin: Arc<dyn source::ReadSource>,
        checked: bool,
        held: Option<source::HeldHandle>,
        nested_copy_capabilities: Option<ArchiveCapabilities>,
    ) -> Self {
        self.location = Some(location);
        self.origin = Some(Origin {
            source: origin,
            checked,
            nested_copy_capabilities,
            _held: held.map(Arc::new),
            opened_read: None,
            uncharged_read: 0,
            outer: None,
        });
        self
    }

    /// Record the files of the archives that this one is inside.
    fn with_outer(mut self, outer: Option<source_files::SourceFiles>) -> Self {
        if let Some(origin) = &mut self.origin {
            origin.outer = outer.map(Arc::new);
        }
        self
    }

    /// Whether the archive has data in files beside it and their folder may
    /// not be read, as in the App Sandbox. Such a file is listed, and
    /// cannot be extracted, until the archive is opened again with access to
    /// the folder.
    pub fn folder_refused(&self) -> bool {
        self.folder_refused
    }

    /// Record that the whole open of this snapshot read `bytes` under its
    /// budget, besides what it read without being charged.
    fn with_opened_read(mut self, bytes: u64) -> Self {
        if let Some(origin) = &mut self.origin {
            origin.opened_read = Some(bytes.saturating_add(origin.uncharged_read));
        }
        self
    }

    /// Record that the open read `bytes` no budget was charged for.
    fn with_uncharged_read(mut self, bytes: u64) -> Self {
        if let Some(origin) = &mut self.origin {
            origin.uncharged_read = bytes;
        }
        self
    }

    /// The same location and origin as `other`, for a new view of the same
    /// document.
    fn with_origin_of(mut self, other: &Self) -> Self {
        self.location.clone_from(&other.location);
        self.origin.clone_from(&other.origin);
        self.cautions.clone_from(&other.cautions);
        if Arc::ptr_eq(&self.session, &other.session) {
            // The same bytes: what reading the members found still holds.
            self.apple_double_state = other.apple_double_state.clone();
        }
        self
    }

    /// The bytes the archive takes: every volume of a set, the parts of a
    /// split or the private copy joined from them, the private copy of an
    /// archive inside another one ([`Self::layer_len`]), or else the file it
    /// was opened from. 0 when none of them can be measured. A set's
    /// volumes count as the provider measured them: a split ZIP is read as
    /// one disk whose rewritten directory can be longer than the files'.
    pub fn archive_bytes(&self) -> u64 {
        self.session
            .source_length()
            .or_else(|| self.layer_len())
            .unwrap_or(0)
    }

    /// Fail with `SourceChanged` when a private copy this snapshot reads,
    /// or the file it was copied from, changed since it was opened.
    pub fn check_backing(&self) -> Result<(), ArchiveError> {
        check_origin(self.origin.as_ref())
    }

    /// `error` of a read of this archive, or that the archive changed since it was
    /// opened. What another program wrote into it reads as damage, or as if the
    /// password were wrong, and the user could throw away a good archive.
    pub(crate) fn or_changed(&self, error: ArchiveError) -> ArchiveError {
        // A stream checks the files of the archive at its start and at its end.
        error.after_a_look(|| {
            let limits = StreamLimits::user_started();
            self.check_backing()?;
            let stream =
                self.session
                    .begin_stream(&self.policy, &limits, &CancellationToken::new())?;
            stream.finish().map(drop)
        })
    }

    /// Open a path only if it still names the published file this save kept.
    pub(crate) fn published_host_file(&self, path: &Path) -> Option<source::HostFile> {
        let file = source::HostFile::open_selected(path).ok()?;
        self.session.matches_host_file(&file).then_some(file)
    }

    /// The selected file and each archive down to this one, joined by
    /// `separator`; the file name alone for an archive opened directly.
    pub fn nesting_path(&self, separator: &str) -> String {
        match &self.location {
            Some(location) => location.nesting_path(separator),
            None => self.path.file_name().map_or_else(
                || self.source.clone(),
                |name| name.to_string_lossy().into_owned(),
            ),
        }
    }

    /// Whether the archive's list of files is encrypted, so its names are
    /// secret too.
    pub fn names_encrypted(&self) -> bool {
        self.session.metadata_properties(None).header_encrypted == Some(true)
    }

    /// Whether `entry` sits in a solid stream, whose entries decode one
    /// after the other: reaching it decodes the ones before it too.
    pub fn in_solid_stream(&self, entry: EntryId) -> bool {
        self.session.solid_group(entry).is_some()
    }

    /// Whether this archive was read from inside an encrypted one (#54):
    /// an enclosing entry, or an enclosing archive's list of files, was
    /// decrypted to reach it, so what it holds is as secret as that.
    pub fn inside_encrypted_layer(&self) -> bool {
        self.location.as_ref().is_some_and(|location| {
            location
                .layers
                .iter()
                .filter_map(|layer| layer.entry.as_ref())
                .any(|entry| entry.encrypted)
        })
    }

    /// Whether this archive was read from a stream a native preview host
    /// lent (#94), which has no path to open again.
    pub fn is_lent(&self) -> bool {
        self.origin
            .as_ref()
            .is_some_and(|origin| origin.source.lent())
    }

    /// Original native path; the display/JSON path is never reopened instead.
    /// Empty for an archive a preview host lent ([`Self::is_lent`]).
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The length of the bytes this archive is read from: the private copy
    /// of an archive inside another one, or the file at [`Self::path`].
    /// `None` when that file cannot be measured.
    pub fn layer_len(&self) -> Option<u64> {
        match &self.origin {
            Some(origin) => Some(origin.source.len()),
            None => fs::metadata(&self.path).ok().map(|metadata| metadata.len()),
        }
    }

    /// Whether a rename or a copy of an entry of `kind` can be staged:
    /// regular files and folders in every format that renames, and
    /// symbolic links where the save keeps their target as it is (ZIP).
    pub fn renames_kind(&self, kind: EntryKind) -> bool {
        matches!(kind, EntryKind::File | EntryKind::Directory)
            || (kind == EntryKind::Symlink && self.session.edits_links())
    }

    pub fn capabilities(&self) -> &ArchiveCapabilities {
        &self.capabilities
    }

    pub fn require(&self, capability: ArchiveCapability) -> Result<(), ArchiveError> {
        if self.capabilities.supports(capability) {
            return Ok(());
        }
        if let Some(reason) = self.capabilities.read_only_reason(capability) {
            return Err(ArchiveError::Unsupported(reason.to_owned()));
        }
        if self.capabilities.declares(capability)
            && let Some(reason) = self.session.disabled_reason(capability)
        {
            return Err(ArchiveError::Unsupported(reason));
        }
        Err(ArchiveError::Unsupported(format!(
            "{} does not support {}",
            self.capabilities.format.label,
            capability.name()
        )))
    }

    /// Check that the entries can be deleted, before the deletion is staged.
    pub fn check_deletion<'a>(
        &self,
        entries: impl IntoIterator<Item = &'a EntryId>,
    ) -> Result<(), ArchiveError> {
        self.require(ArchiveCapability::Delete)?;
        entries
            .into_iter()
            .try_for_each(|&id| self.session.check_deletion(id))
    }

    pub fn entry(&self, id: EntryId) -> Option<&ArchiveEntry> {
        self.entries
            .get(usize::try_from(id).ok()?)
            .filter(|entry| entry.id == id)
    }
}

impl ArchiveEntry {
    /// This entry as `name`, with only what an extraction reads. The records of
    /// the format, the other readings of its name and its warnings take most of
    /// the memory of a list.
    fn for_extraction(&self, name: String) -> Self {
        Self {
            name: NameResolution {
                display: name,
                diagnostics: Vec::new(),
                candidates: Vec::new(),
                ..self.name
            },
            raw_name_hex: String::new(),
            raw_extra_hex: String::new(),
            raw_comment_hex: String::new(),
            raw_local_name_hex: String::new(),
            raw_local_extra_hex: String::new(),
            modified: self.modified.clone(),
            warnings: Vec::new(),
            container: self.container.clone(),
            link: self.link.clone(),
            ..*self
        }
    }

    /// Whether this is the folder that the archive was made in, `./`, which
    /// some programs store. It is the place the archive is extracted to and no
    /// item of its own. One that has data is an item: something would be lost.
    pub fn is_top_folder(&self) -> bool {
        self.is_directory
            && self.size == 0
            && self
                .name
                .display
                .split('/')
                .all(|name| matches!(name, "" | "."))
    }
}

/// How a verified archive becomes visible at its destination path.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Publication {
    /// Create a filename that does not exist yet. An existing object fails.
    #[default]
    NewFile,
    /// Atomically replace the archive this snapshot was opened from.
    ReplaceSource,
    /// Atomically replace an existing regular file after an explicit overwrite
    /// decision, such as a native Save panel's replace confirmation.
    ReplaceExisting,
}

#[derive(Clone, Debug, Serialize)]
pub struct EditReport {
    pub destination: String,
    /// Rules for the written ZIP records. Counts below describe this save.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata_policy: Option<MetadataPolicy>,
    /// The committed publication. `ReplaceExisting` naming the opened source is
    /// reported as `ReplaceSource`.
    pub publication: Publication,
    pub entries_removed: usize,
    pub entries_renamed: usize,
    pub entries_converted: usize,
    /// Empty folders added as explicit directory records.
    pub folders_created: usize,
    /// The save replaced or removed the archive comment.
    pub archive_comment_changed: bool,
    /// Files from disk written as new entries.
    pub files_added: usize,
    /// File entries whose content a disk file replaced.
    pub files_replaced: usize,
    /// Folders from disk written as directory records.
    pub folders_added: usize,
    /// Copies of entries written under new paths.
    pub entries_copied: usize,
    pub entries_retained: usize,
    /// What the save encrypted or decrypted, in a ZIP.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encryption: Option<RewriteEncryption>,
    pub bytes_written: u64,
    /// The provider verified retained data. The field name is kept for compatibility.
    pub retained_crc32_verified: bool,
    /// Retained files whose packed data the save copied as it was, without
    /// decoding it.
    pub retained_copied: usize,
    /// Of those, the files nothing checked: the source had no recovery
    /// record, or an ASAR archive no SHA-256, to check them against. Test
    /// decodes them.
    pub retained_unverified: usize,
    /// The source's date or identity changed after it was opened, but its
    /// metadata revision did not, so the save ran against the current file.
    pub source_revalidated: bool,
    /// Problems observed after the commit point. The new archive is published;
    /// these never mean the previous file was restored.
    pub post_commit_warnings: Vec<String>,
}

#[derive(Debug)]
pub struct SavedArchive {
    pub report: EditReport,
    /// The verified copy, associated with its published native path.
    pub snapshot: ArchiveSnapshot,
}

pub type SavedZip = SavedArchive;
pub type ZipEditReport = EditReport;

pub fn supports_zip_removal(snapshot: &ArchiveSnapshot) -> bool {
    snapshot.capabilities.format.id == "zip"
        && snapshot.capabilities.supports(ArchiveCapability::Delete)
}

#[derive(Clone, Debug, Serialize)]
pub struct EntryPreview {
    pub entry_id: EntryId,
    #[serde(skip)]
    pub bytes: Vec<u8>,
    pub data_hex: String,
    /// Present only when the complete payload is valid UTF-8.
    pub text: Option<String>,
    /// The provider verified the payload. The JSON field name is historical.
    pub crc32_verified: bool,
}

/// A complete payload without allocated text or hex copies.
#[derive(Clone, Debug)]
pub struct EntryPreviewPayload {
    pub entry_id: EntryId,
    pub bytes: Arc<Vec<u8>>,
    /// The provider verified the payload using the archive format's check.
    pub crc32_verified: bool,
}

impl EntryPreviewPayload {
    pub fn text(&self) -> Option<&str> {
        std::str::from_utf8(&self.bytes).ok()
    }
}

#[derive(Clone, Debug)]
pub struct ArchiveLimits {
    pub max_entries: u64,
    pub max_central_directory_bytes: u64,
    /// Original central-directory bytes, archive comment and all retained local
    /// headers/names/extras. Parsed models and presentations add bounded overhead.
    pub max_metadata_bytes: u64,
    /// Cumulative physical reads, including repeated metadata verification.
    pub max_read_bytes: u64,
    pub max_preview_bytes: u64,
    pub max_preview_compressed_bytes: u64,
    /// Cooperative wall-clock limit; it cannot interrupt an OS-blocked file read.
    /// [`Duration::MAX`] means no time limit: code that turns it into a
    /// deadline uses [`ArchiveLimits::deadline`].
    pub operation_timeout: Duration,
    /// What a decoder may take: a stream's dictionary or window, a 7z
    /// block's dictionary, or a decoded 7z header.
    pub decoder_memory: DecoderMemory,
}

impl ArchiveLimits {
    /// Limits for an open the user started, watches and can cancel: opening
    /// an archive the user chose, reopening it, and reading a saved
    /// archive's listing back. It has no entry count, metadata size, read or
    /// time budget. The preview limits stay, because they bound the payload
    /// a preview holds in memory. Decoders take the memory they need while
    /// it is available ([`DecoderMemory::Available`]). The path depth and
    /// length rules do not come from these limits and still apply.
    ///
    /// [`ArchiveLimits::default`] remains the short budget for background
    /// work the user is not waiting on, such as the automatic preview of
    /// the selected entry.
    pub fn user_started() -> Self {
        Self {
            max_entries: u64::MAX,
            max_central_directory_bytes: u64::MAX,
            max_metadata_bytes: u64::MAX,
            max_read_bytes: u64::MAX,
            operation_timeout: Duration::MAX,
            decoder_memory: DecoderMemory::Available,
            ..Self::default()
        }
    }

    /// The deadline for work started at `started`, or `None` without a time
    /// limit.
    pub fn deadline(&self, started: std::time::Instant) -> Option<std::time::Instant> {
        started.checked_add(self.operation_timeout)
    }
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_central_directory_bytes: 32 * 1024 * 1024,
            max_metadata_bytes: 32 * 1024 * 1024,
            max_read_bytes: 256 * 1024 * 1024,
            max_preview_bytes: 256 * 1024,
            max_preview_compressed_bytes: 16 * 1024 * 1024,
            operation_timeout: Duration::from_secs(15),
            decoder_memory: DecoderMemory::Background(memory::BACKGROUND_DECODER_MEMORY),
        }
    }
}

#[derive(Clone, Debug)]
pub struct StreamLimits {
    pub max_entries: u64,
    pub max_entry_bytes: u64,
    pub max_total_bytes: u64,
    /// Cumulative physical reads, including source metadata verification.
    pub max_read_bytes: u64,
    /// Cooperative timeout covering the complete streaming session.
    /// [`Duration::MAX`] means no time limit: code that turns it into a
    /// deadline uses [`StreamLimits::deadline`].
    pub operation_timeout: Duration,
    /// What a decoder may take, as [`ArchiveLimits::decoder_memory`].
    pub decoder_memory: DecoderMemory,
}

impl StreamLimits {
    /// Limits for work the user started, watches and can cancel, such as
    /// Extract and Test: no entry count, size, read or time budget. The
    /// opened listing already bounds the entries, and extraction is bounded
    /// by the free space it keeps on the destination (at most
    /// [`FREE_SPACE_RESERVE`]). Decoders take the memory they need while
    /// it is available.
    pub fn user_started() -> Self {
        Self {
            max_entries: u64::MAX,
            max_entry_bytes: u64::MAX,
            max_total_bytes: u64::MAX,
            max_read_bytes: u64::MAX,
            operation_timeout: Duration::MAX,
            decoder_memory: DecoderMemory::Available,
        }
    }

    /// Limits for a file that a program reads from a mounted archive. The
    /// program can give up, so neither time nor the distance to the file
    /// ends the read. Requests also come from thumbnails, so a decoder gets
    /// the memory of background work.
    pub fn for_folders() -> Self {
        Self {
            decoder_memory: Self::default().decoder_memory,
            ..Self::user_started()
        }
    }

    /// The deadline for work started at `started`, or `None` without a time
    /// limit.
    pub fn deadline(&self, started: std::time::Instant) -> Option<std::time::Instant> {
        started.checked_add(self.operation_timeout)
    }

    /// The same limits for the rest of the work started at `started`. No
    /// time limit stays none.
    pub(in crate::archive) fn remaining(&self, started: std::time::Instant) -> Self {
        let mut rest = self.clone();
        if rest.operation_timeout != Duration::MAX {
            rest.operation_timeout = rest.operation_timeout.saturating_sub(started.elapsed());
        }
        rest
    }
}

impl Default for StreamLimits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_entry_bytes: 1024 * 1024 * 1024,
            max_total_bytes: 4 * 1024 * 1024 * 1024,
            max_read_bytes: 8 * 1024 * 1024 * 1024,
            operation_timeout: Duration::from_secs(300),
            decoder_memory: DecoderMemory::Background(memory::BACKGROUND_DECODER_MEMORY),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct StreamProgress {
    pub entry_id: EntryId,
    /// Bytes decoded and discarded so far to reach the entries, such as the
    /// members before them in a solid RAR. Reported while the provider
    /// works on them, before the entry's own bytes arrive.
    pub bytes_discarded: u64,
    pub entry_bytes_written: u64,
    pub total_bytes_written: u64,
    pub entry_size: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct StreamedEntry {
    pub entry_id: EntryId,
    pub bytes_written: u64,
    pub crc32_verified: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct StreamTotals {
    /// Entries whose local metadata, complete output and CRC were verified.
    pub entries: u64,
    /// Bytes actually accepted by sinks, including a partial entry on failure.
    pub bytes_written: u64,
    pub bytes_read: u64,
    /// Bytes decoded and discarded to reach the wanted entries, such as the
    /// members before them in a solid RAR.
    pub bytes_discarded: u64,
}

/// Cooperative cancellation, checked between bounded reads and metadata records.
#[derive(Clone, Debug, Default)]
pub struct CancellationToken {
    flag: Arc<AtomicBool>,
    /// The token this one was made from with [`CancellationToken::child`]:
    /// canceling it cancels this one too.
    parent: Option<Arc<CancellationToken>>,
}

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// Share a monotonic cancellation flag with the process integration.
    /// All owners may set it to true, and no owner should reset it.
    pub fn from_shared_flag(flag: Arc<AtomicBool>) -> Self {
        Self { flag, parent: None }
    }

    /// A token that is canceled when this one is, and can also be
    /// canceled alone. Some reader libraries see only its own flag, so
    /// whoever made it also cancels it when this token is canceled.
    pub fn child(&self) -> Self {
        Self {
            flag: Arc::default(),
            parent: Some(Arc::new(self.clone())),
        }
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire)
            || self
                .parent
                .as_ref()
                .is_some_and(|parent| parent.is_cancelled())
    }

    /// The flag itself, for a library that has a token of its own and can
    /// watch a flag. It becomes true when this token is canceled, and nobody
    /// should set it back to false.
    ///
    /// A token made with [`CancellationToken::child`] has its own flag, which
    /// stays false when only the parent is canceled.
    pub fn shared_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.flag)
    }

    pub(crate) fn check(&self) -> Result<(), ArchiveError> {
        if self.is_cancelled() {
            Err(ArchiveError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// A layout of one archive across several files, or a file that belongs
/// to one, that ArcForge recognizes and does not read from where it is
/// (#84). It is refused with this reason and never read as another layout:
/// no part of a split ZIP, nor its parts joined, is taken for a ZIP of one
/// file. A split ZIP opens from its own files in a folder (#491).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnsupportedLayout {
    /// A file of a split ZIP, name.z01, name.z02, … name.zip, where its set
    /// cannot be read: inside another archive, named otherwise, or joined
    /// end to end. It starts with the spanning signature and has no end
    /// record, its end record or ZIP64 locator names another disk, or
    /// nothing else claims a file named name.zNN that has another file of
    /// the set beside it (#491).
    SplitZip,
    /// A RAR recovery volume (.rev), which RAR uses to rebuild a volume
    /// of its set and which holds no files of its own (#83): a RAR 5 one
    /// by its signature, a RAR 3 one by its trailer or old-style name with
    /// a volume of its set beside it.
    RarRecoveryVolume,
    /// One volume of a RAR volume set read from inside another file, such
    /// as an entry of another archive, where its other volumes are not
    /// files beside it.
    EnclosedRarVolume,
    /// A ZIP with an encrypted entry, in the edition that opens no archive
    /// with a password.
    EncryptedZip,
    /// One volume of an InstallShield 3 archive that was split over several
    /// disks (#1018).
    #[serde(rename = "installshield_volume")]
    InstallShieldVolume,
}

impl UnsupportedLayout {
    /// What the file is, for messages.
    pub fn description(self) -> &'static str {
        match self {
            Self::SplitZip => "a file of a split ZIP archive (name.z01, name.z02, … name.zip)",
            Self::RarRecoveryVolume => "a RAR recovery volume",
            Self::EnclosedRarVolume => "one volume of a RAR volume set, inside another file",
            Self::EncryptedZip => "an encrypted ZIP archive",
            Self::InstallShieldVolume => "one volume of an InstallShield 3 archive",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum ArchiveError {
    Io(String),
    InvalidArchive(String),
    Unsupported(String),
    /// The file belongs to a layout of several files that ArcForge
    /// recognizes and does not read, such as a split ZIP (#84).
    UnsupportedLayout(UnsupportedLayout),
    /// ArcForge reads this kind of file, and the level of the app that the user
    /// has does not (#1161). Nothing is wrong with the file.
    NeedsLevel {
        /// The ID of the format's record.
        format: String,
        /// The format as people call it.
        label: String,
        level: crate::Level,
    },
    LimitExceeded(String),
    Cancelled,
    SourceChanged,
    RewriteReviewChanged {
        stage_warnings: Vec<String>,
    },
    EntryNotFound(EntryId),
    /// An entry reference from another snapshot, source revision or
    /// provider. Reopen the archive and select the entry again.
    StaleEntryReference(EntryId),
    /// A filter chose entries of an earlier state of the document: its names,
    /// its staged changes or the archive changed since.
    StaleSelection,
    /// The format is supported by a provider that is not available here,
    /// such as one whose codec failed its self-check. This is not a
    /// statement about the input.
    ProviderUnavailable {
        provider: String,
        reason: String,
    },
    /// A password was given and the provider rejected it. The input may
    /// still be intact. `evidence` says whether the format's own check
    /// rejected the password, or only a checksum failed after decryption,
    /// which damaged data would also cause.
    WrongPassword {
        entry_id: Option<EntryId>,
        evidence: PasswordEvidence,
    },
    /// The data is encrypted and no password was given. `None` means the
    /// archive's headers are encrypted, so nothing can be listed without one.
    PasswordRequired {
        entry_id: Option<EntryId>,
    },
    /// The entry does not decode to its checksum, and its format does not
    /// say which files are encrypted. It is damaged, or it has a password
    /// that was not given. `problem` is what went wrong without one.
    DamagedOrEncrypted {
        entry_id: EntryId,
        problem: String,
    },
    HashMismatch {
        entry_id: EntryId,
        expected_sha256: String,
        actual_sha256: String,
    },
    FilenameEncodingRequired(Vec<EntryId>),
    UnsafeEntryPath {
        entry_id: EntryId,
        reason: String,
    },
    PathCollision {
        path: String,
        entries: Vec<EntryId>,
    },
    InvalidDestination(String),
    /// The actions after the operation cannot be done as they were planned.
    /// Found before the work, so nothing was written.
    PostActions(String),
    /// The filter for an extraction takes none of the selected entries.
    FilterTakesNothing,
    DestinationExists(String),
    /// Parts of an earlier archive with the same name are where the parts of
    /// a new one go. Nothing replaces them, and one that stays would be read
    /// as a part of the new archive.
    EarlierVolumes {
        paths: Vec<String>,
    },
    DestinationChanged,
    /// Extraction into an existing folder stopped before writing because
    /// these outputs exist and their choice is Stop, or does not apply to
    /// what is there. `paths` names the first of them.
    OutputConflicts {
        count: u64,
        paths: Vec<String>,
    },
    /// The existing destination cannot be replaced by this user, for example a
    /// read-only, locked, in-use or foreign-owned file.
    DestinationNotWritable {
        path: String,
        reason: String,
    },
    /// The operation needs this folder, and the user has allowed ArcForge
    /// only files in it. Nothing was published. Only a variant in the App
    /// Sandbox reports it.
    FolderNotGranted {
        folder: String,
        /// The folder as the file system has it, to ask the user for it.
        #[serde(skip)]
        native: Box<std::path::PathBuf>,
    },
    /// The destination volume is low on free space. Extraction has no size
    /// limit; it stops while `reserve` bytes are still free so the disk does
    /// not fill. `needed` is set when recorded sizes showed the shortfall
    /// before anything was written.
    InsufficientSpace {
        available: u64,
        needed: Option<u64>,
        reserve: u64,
    },
    /// A decoder needs more memory than the work may take: `needed` bytes
    /// for a dictionary, a window or a decoded header, past `limit`.
    /// Nothing was allocated for it. Work the user starts may go on once
    /// the user agrees ([`DecoderMemory::Agreed`]) or sets a larger bound.
    MemoryNeeded {
        needed: u64,
        limit: MemoryLimit,
    },
    /// The same for the method that compresses a new entry. A lower level or
    /// another method needs less.
    EncoderMemoryNeeded {
        needed: u64,
        limit: MemoryLimit,
    },
    /// The volume of the temporary folder is low on free space for a
    /// private copy, such as the entry a nested open decodes. Like
    /// extraction, the copy has no size limit and stops while `reserve`
    /// bytes are still free in `folder`'s volume.
    SpoolSpace {
        folder: String,
        available: u64,
        needed: Option<u64>,
        reserve: u64,
    },
    /// A fully verified output could not be published. The destination and
    /// source were not replaced; the verified archive remains at `recovery_path`.
    SaveNotPublished {
        reason: String,
        recovery_path: String,
    },
    /// An error interrupted per-input creation after verified files were saved.
    CreateBatchIncomplete {
        published: Vec<CreateReport>,
        destination_verified: bool,
        cause: Box<ArchiveError>,
    },
    /// The volume size chosen for a new volume set cannot hold a volume's
    /// headers with the header of a file to add. Nothing was published.
    VolumeTooSmall {
        volume_size: u64,
    },
    /// A file or folder to add is missing, unreadable, or not the version
    /// that was staged. Nothing was published.
    InputUnavailable {
        path: String,
        reason: String,
    },
    /// The file can be read in more than one way and none is the default:
    /// a program with more than one archive after it, or other content
    /// with an archive inside. Choose one with Open As (#53).
    InterpretationRequired {
        interpretations: Vec<Interpretation>,
        /// The choice that named none of them, or more than one.
        #[serde(skip_serializing_if = "Option::is_none")]
        choice: Option<String>,
    },
    /// A file the archive needs beside it is not there, such as the next
    /// volume of a set. `searched` names the folders looked in.
    MissingSidecar {
        kind: String,
        /// The name, for people.
        reference: String,
        searched: Vec<String>,
        /// The name as the file system has it, which a file chosen for it
        /// is given under: on Linux it need not be UTF-8. Boxed, so the
        /// error stays as small as it was.
        #[serde(skip)]
        native: Box<std::ffi::OsString>,
    },
    /// A file the archive refers to was refused: a name with a folder or
    /// `..`, an absolute or device path, a link, a cycle, or a kind that
    /// is opened only after the user chooses it. `selectable` says whether
    /// choosing the file would do.
    SidecarDenied {
        kind: String,
        reference: String,
        reason: String,
        selectable: bool,
        /// See [`ArchiveError::MissingSidecar`].
        #[serde(skip)]
        native: Box<std::ffi::OsString>,
    },
}

/// A file that has the data which some entries of an open archive lack (#1139).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MissingSource {
    /// How many files lack their data.
    pub files: u64,
    /// The [`ArchiveError::MissingSidecar`] that opening one of them gives, with
    /// the name that the user chooses the file under.
    pub error: ArchiveError,
}

/// The files that [`ArchiveError::EarlierVolumes`] names in its text.
const EARLIER_VOLUMES_NAMED: usize = 3;

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => write!(f, "archive I/O failed: {message}"),
            Self::InvalidArchive(message) => write!(f, "invalid archive: {message}"),
            Self::Unsupported(message) => write!(f, "unsupported archive operation: {message}"),
            Self::UnsupportedLayout(layout) => write!(
                f,
                "unsupported archive layout: {}, which ArcForge does not read",
                layout.description()
            ),
            Self::NeedsLevel { label, level, .. } => {
                write!(f, "{label} is a format of {}", level.product())
            }
            Self::LimitExceeded(message) => write!(f, "archive limit exceeded: {message}"),
            Self::Cancelled => f.write_str("archive operation canceled"),
            Self::SourceChanged => {
                f.write_str("archive source changed; reopen it before continuing")
            }
            Self::RewriteReviewChanged { stage_warnings } => {
                if stage_warnings.is_empty() {
                    f.write_str("The rewrite review changed. Run --dry-run again with the intended destination and edits")
                } else {
                    write!(
                        f,
                        "The verified stage has metadata losses that were unavailable in the dry run. {}",
                        stage_warnings.join(". ")
                    )
                }
            }
            Self::EntryNotFound(id) => {
                write!(f, "entry {id} does not belong to this archive snapshot")
            }
            Self::StaleEntryReference(id) => write!(
                f,
                "entry {id} was selected in an earlier view of this archive; reopen it and select the entry again"
            ),
            Self::StaleSelection => f.write_str(
                "the archive changed after the filter was applied; apply the filter again",
            ),
            Self::ProviderUnavailable { provider, reason } => {
                write!(f, "the {provider} provider is not available: {reason}")
            }
            Self::WrongPassword {
                entry_id: Some(id),
                evidence: PasswordEvidence::CheckValue,
            } => {
                write!(f, "the password is wrong for entry {id}")
            }
            Self::WrongPassword {
                entry_id: Some(id),
                evidence: PasswordEvidence::Checksum,
            } => write!(
                f,
                "entry {id} failed its checksum after decryption: the password is wrong or the data is damaged"
            ),
            Self::WrongPassword {
                entry_id: None,
                evidence: PasswordEvidence::CheckValue,
            } => f.write_str("the password is wrong"),
            Self::WrongPassword {
                entry_id: None,
                evidence: PasswordEvidence::Checksum,
            } => f.write_str(
                "the archive's headers failed their checksum after decryption: the password is wrong or the archive is damaged",
            ),
            Self::PasswordRequired { entry_id: Some(id) } => {
                write!(f, "entry {id} is encrypted and needs a password")
            }
            Self::DamagedOrEncrypted { entry_id, problem } => write!(
                f,
                "entry {entry_id} is damaged or has a password, which this format does not mark: {problem}"
            ),
            Self::PasswordRequired { entry_id: None } => {
                f.write_str("the archive's headers are encrypted and need a password")
            }
            Self::HashMismatch {
                entry_id,
                expected_sha256,
                actual_sha256,
            } => {
                write!(
                    f,
                    "SHA-256 mismatch for entry {entry_id} (expected {expected_sha256}, got {actual_sha256})"
                )
            }
            Self::FilenameEncodingRequired(entries) => write!(
                f,
                "an explicit filename encoding or name choice is required for {} selected entries",
                entries.len()
            ),
            Self::UnsafeEntryPath { entry_id, reason } => {
                write!(f, "unsafe extraction path for entry {entry_id}: {reason}")
            }
            Self::PathCollision { path, entries } => write!(
                f,
                "{} archive entries map to the same output path {}",
                entries.len(),
                Quoted(path)
            ),
            Self::FilterTakesNothing => {
                f.write_str("the filter takes none of these entries, so nothing was extracted")
            }
            Self::PostActions(message) => {
                write!(f, "the actions afterward are not possible: {message}")
            }
            Self::InvalidDestination(message) => {
                write!(f, "invalid destination: {message}")
            }
            Self::DestinationExists(path) => {
                write!(f, "destination already exists: {}", Quoted(path))
            }
            Self::EarlierVolumes { paths } => {
                f.write_str("the folder has parts of an earlier archive with this name: ")?;
                for (index, path) in paths.iter().take(EARLIER_VOLUMES_NAMED).enumerate() {
                    write!(f, "{}{}", if index == 0 { "" } else { ", " }, Quoted(path))?;
                }
                if paths.len() > EARLIER_VOLUMES_NAMED {
                    write!(f, " and {} more", paths.len() - EARLIER_VOLUMES_NAMED)?;
                }
                f.write_str(". They would break the new archive. Move them away or choose another name")
            }
            Self::DestinationChanged => f.write_str("destination changed during the operation"),
            Self::OutputConflicts { count, paths } => {
                let named = paths
                    .iter()
                    .map(|path| Quoted(path).to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                let more = count.saturating_sub(paths.len() as u64);
                if more == 0 {
                    write!(f, "{count} outputs already exist: {named}")
                } else {
                    write!(f, "{count} outputs already exist: {named} and {more} more")
                }
            }
            Self::DestinationNotWritable { path, reason } => {
                write!(f, "cannot replace {}: {reason}", Quoted(path))
            }
            Self::FolderNotGranted { folder, .. } => {
                write!(f, "macOS has not allowed ArcForge to use the folder {}", Quoted(folder))
            }
            Self::InsufficientSpace {
                available,
                needed: Some(needed),
                reserve,
            } => write!(
                f,
                "the destination has {} free, and writing {} would leave less than the {} ArcForge keeps free; nothing was written",
                free_space::size_label(*available),
                free_space::size_label(*needed),
                free_space::size_label(*reserve),
            ),
            Self::InsufficientSpace {
                available,
                needed: None,
                reserve,
            } => write!(
                f,
                "stopped with {} free on the destination, to keep {} free so the disk does not fill",
                free_space::size_label(*available),
                free_space::size_label(*reserve),
            ),
            Self::EncoderMemoryNeeded { needed, limit } => {
                let (needed, bound) = memory::memory_labels(*needed, limit.bytes());
                write!(f, "compressing needs {needed} of memory at this level, ")?;
                match limit {
                    MemoryLimit::Available { .. } => write!(f, "and {bound} is available now"),
                    MemoryLimit::Unmeasured { .. } => write!(
                        f,
                        "and the memory available could not be measured; without that, work takes no more than {bound}"
                    ),
                    MemoryLimit::Allowed { .. }
                    | MemoryLimit::Background { .. }
                    | MemoryLimit::Unasked { .. } => {
                        write!(f, "more than the {bound} allowed")
                    }
                }
            }
            Self::MemoryNeeded { needed, limit } => {
                let (needed, bound) = memory::memory_labels(*needed, limit.bytes());
                match limit {
                    MemoryLimit::Background { .. } => write!(
                        f,
                        "decoding needs {needed} of memory, more than the {bound} that work in the background may take; work you start, such as extracting or testing, can take it"
                    ),
                    MemoryLimit::Available { .. } => write!(
                        f,
                        "decoding needs {needed} of memory, and {bound} is available now"
                    ),
                    MemoryLimit::Unmeasured { .. } => write!(
                        f,
                        "decoding needs {needed} of memory, and the memory available could not be measured; without that, work takes no more than {bound}"
                    ),
                    MemoryLimit::Allowed { .. } => write!(
                        f,
                        "decoding needs {needed} of memory, more than the {bound} allowed"
                    ),
                    MemoryLimit::Unasked { .. } => write!(
                        f,
                        "decoding needs {needed} of memory, more than the {bound} taken without asking, as RAR reads a larger dictionary only when allowed"
                    ),
                }
            }
            Self::SpoolSpace {
                folder,
                available,
                needed,
                reserve,
            } => {
                write!(
                    f,
                    "not enough free space in “{folder}” for a private copy: {} free",
                    free_space::size_label(*available)
                )?;
                if let Some(needed) = needed {
                    write!(f, ", the copy needs {}", free_space::size_label(*needed))?;
                }
                write!(
                    f,
                    ", and ArcForge keeps {} free on that volume so the disk does not fill",
                    free_space::size_label(*reserve)
                )
            }
            Self::VolumeTooSmall { volume_size } => write!(
                f,
                "volumes of {volume_size} bytes cannot hold a volume's headers and the header of a file to add; choose a larger volume size"
            ),
            Self::InputUnavailable { path, reason } => {
                write!(f, "{} {reason}; nothing was saved", Quoted(path))
            }
            Self::InterpretationRequired {
                interpretations,
                choice,
            } => {
                let ids = interpretations
                    .iter()
                    .map(|item| item.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                match choice {
                    Some(choice) => write!(
                        f,
                        "“{choice}” does not name exactly one way to read the file; choose one of {ids}"
                    ),
                    None => write!(f, "choose how to read the file: {ids}"),
                }
            }
            Self::MissingSidecar {
                kind,
                reference,
                searched,
                ..
            } => {
                write!(f, "the archive needs its {kind} {}, which is missing", Quoted(reference))?;
                if !searched.is_empty() {
                    write!(f, " from {}", searched.join(", "))?;
                }
                Ok(())
            }
            Self::SidecarDenied {
                kind,
                reference,
                reason,
                ..
            } => write!(f, "the archive's {kind} {} was refused: {reason}", Quoted(reference)),
            Self::SaveNotPublished {
                reason,
                recovery_path,
            } => write!(
                f,
                "the verified archive was not published ({reason}); it was kept at {}",
                Quoted(recovery_path)
            ),
            Self::CreateBatchIncomplete {
                published,
                destination_verified,
                cause,
            } => {
                // The outputs of one batch are all ZIPs or all streams of
                // one format.
                let stream = published.first().and_then(|report| {
                    stream::StreamFormat::ALL
                        .into_iter()
                        .find(|format| format.id() == report.format)
                });
                let (kind, label) = match (stream, published.len()) {
                    (Some(format), 1) => (format.name(), "file"),
                    (Some(format), _) => (format.name(), "files"),
                    (None, 1) => ("ZIP", "archive"),
                    (None, _) => ("ZIP", "archives"),
                };
                write!(f, "saved {} {kind} {label} before stopping. ", published.len())?;
                match cause.as_ref() {
                    Self::InputUnavailable { path, reason } => write!(f, "{} {reason}.", Quoted(path))?,
                    cause => write!(f, "{cause}.")?,
                }
                if !destination_verified {
                    f.write_str(" The destination folder could no longer be verified.")?;
                }
                f.write_str(" Paths at the time of saving:")?;
                for report in published {
                    write!(f, "\n  {}", Quoted(&report.destination))?;
                    for warning in &report.post_commit_warnings {
                        write!(f, "\n    {warning}")?;
                    }
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for ArchiveError {}

impl ArchiveError {
    /// Whether it can come from data that another program wrote into the archive.
    fn is_about_the_data(&self) -> bool {
        matches!(
            self,
            Self::Io(_)
                | Self::InterpretationRequired { .. }
                | Self::MissingSidecar { .. }
                | Self::SidecarDenied { .. }
                | Self::InvalidArchive(_)
                | Self::Unsupported(_)
                | Self::UnsupportedLayout(_)
                | Self::WrongPassword { .. }
                | Self::DamagedOrEncrypted { .. }
        )
    }
}

impl ArchiveError {
    /// This error of a read, after a second `look` at the file. Another program can have
    /// changed the file meanwhile. When the look fails as the read did, a disk or a
    /// connection is the reason, and nothing says that the archive is damaged.
    fn after_a_look(self, look: impl FnOnce() -> Result<(), Self>) -> Self {
        if !self.is_about_the_data() {
            return self;
        }
        match look() {
            Err(Self::SourceChanged) => Self::SourceChanged,
            Err(lost @ Self::Io(_)) if !matches!(self, Self::Io(_)) => lost,
            _ => self,
        }
    }
}

/// Whether a decoder refused the data, which is then damaged. The LZMA decoder
/// reports data that breaks its rules as an error of no kind. A refusal of
/// ArcForge that comes through the decoder, or an error of the system, stays
/// what it is.
fn refused_by_decoder(error: &std::io::Error) -> bool {
    match error.kind() {
        std::io::ErrorKind::InvalidInput | std::io::ErrorKind::InvalidData => true,
        std::io::ErrorKind::Other => {
            error.raw_os_error().is_none()
                && !error
                    .get_ref()
                    .is_some_and(|inner| inner.is::<ArchiveError>())
        }
        _ => false,
    }
}

/// What a write says at the largest file that the file system, or a limit
/// of the process, allows.
const FILE_TOO_LARGE: &str = "the file is too large: its file system, or a limit set for this program, holds no more; FAT32 ends at 4 GiB";

impl From<std::io::Error> for ArchiveError {
    fn from(error: std::io::Error) -> Self {
        if let Some(typed) = error
            .get_ref()
            .and_then(|error| error.downcast_ref::<ArchiveError>())
        {
            return typed.clone();
        }
        match error.kind() {
            std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::InvalidData => {
                Self::InvalidArchive(error.to_string())
            }
            std::io::ErrorKind::FileTooLarge => Self::Io(FILE_TOO_LARGE.into()),
            _ => Self::Io(error.to_string()),
        }
    }
}

impl From<zip::result::ZipError> for ArchiveError {
    fn from(error: zip::result::ZipError) -> Self {
        match error {
            zip::result::ZipError::Io(error) => Self::from(error),
            zip::result::ZipError::UnsupportedArchive(message) => Self::Unsupported(message.into()),
            other => Self::InvalidArchive(other.to_string()),
        }
    }
}
