//! Validated, capability-scoped extraction into a new or an existing
//! directory.
//!
//! New files are created exclusively and written in place. A replaced file is
//! written to a temporary file in the same folder and renamed over the old one,
//! so the old file stays intact until the new copy is complete. A failed or
//! cancelled job keeps what it wrote and reports the incomplete entry; it is not
//! a transaction and never recursively removes a path that another process may
//! own.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, File, OpenOptions};
use caseless::Caseless;
use same_file::Handle;
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

use super::apple_double_index::{
    MembersRead, apple_double_describes, read_members, unread_members,
};
#[cfg(unix)]
use super::destination::path_is;
#[cfg(unix)]
use super::destination::private_directory_builder;
#[cfg(any(not(unix), test))]
use super::destination::same_directory;
use super::destination::{DestinationParent, directory_builder, directory_identity, is_directory};
use super::free_space::{self, SpaceGuard};
use super::inventory::verify_view_revision;
use super::names::Quoted;
use super::native_names::{native, native_length, planned_name};
use super::network_flush::{self, Volume};
#[cfg(target_os = "macos")]
pub use super::placement::ObservedTarget;
use super::placement::{
    BlockReason, ConflictChoice, Decision, ExistingKind, MAX_KEEP_BOTH, SkipReason, decide,
    keep_both_candidate, keep_both_name, probe,
};
use super::provider::EXTRACTED_MARK_NOT_KEPT;
#[cfg(not(windows))]
use super::provider::move_new;
use super::source_files::SourceFiles;
use super::{
    AppleDoubleAction, AppleDoubleChoice, AppleDoubleContent, AppleDoubleItem, AppleDoubleOf,
    AppleDoubleOutcome, AppleDoubleSkip, AppleDoubleTarget, ArchiveCapability, ArchiveEntry,
    ArchiveError, ArchiveSnapshot, CancellationToken, DownloadMark, EntryAccess, EntryId,
    EntryKind, EntryLink, EntryStream, FilenameChoice, FilenameEncoding, MetadataOperation,
    MetadataPolicy, ModifiedTime, NameCandidate, NameCandidateId, NameResolution, NameState,
    SEQUESTERED_FOLDER, StreamLimits, StreamProgress, StreamedEntry, begin_stream,
};

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "extraction_mc.rs"]
mod mc;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub use mc::{McTemporaryOutput, export_entry_to_mc_temporary};

#[path = "extraction_metadata.rs"]
mod metadata;

#[path = "extraction_apple_double.rs"]
mod apple_double;
#[path = "extraction_damaged.rs"]
pub(in crate::archive) mod damaged;
#[path = "extraction_holes.rs"]
mod holes;
#[path = "extraction_links.rs"]
mod links;
// Creation applies extraction's rule to the links it stores.
pub(in crate::archive) use links::{Refusal as LinkRefusal, Target as LinkTarget};
#[path = "extraction_names.rs"]
mod names;
use disk_names::DiskNames;
#[cfg(test)]
pub(in crate::archive) use names::test_rules;
pub use names::{
    ChangedName, NameChoice, NameProblem, WrittenNames, is_local_file_name, local_file_name,
    path_below,
};
use names::{NameRules, Namer, Numbers, check_not_a_stage};
pub(in crate::archive) use names::{below_destination, check_reach};
#[path = "extraction_characters.rs"]
mod characters;
#[path = "extraction_disk_names.rs"]
mod disk_names;
#[cfg(test)]
pub(in crate::archive) use disk_names::test_names;
#[path = "extraction_order.rs"]
mod order;
use order::{ArchivePath, Arrival, InOrder, Naming};

/// Whether an extraction into `folder` takes two names for one file. Tests ask
/// it because a Linux file system can keep names apart that differ in case.
#[cfg(test)]
pub(in crate::archive) fn one_file(folder: &Path, a: &str, b: &str) -> bool {
    let rules = NameRules::at(folder, Placement::ExistingDirectory);
    rules.key(a) == rules.key(b)
}
#[path = "extraction_spool.rs"]
mod spool;
#[path = "extraction_stage.rs"]
mod stage;
#[path = "extraction_stream.rs"]
mod streaming;
#[cfg(test)]
pub(in crate::archive) use streaming::take_visits;
pub use streaming::{StreamedExtraction, StreamedReport, extract_archive_streaming};

#[cfg(target_os = "macos")]
#[path = "extraction_promise_replace.rs"]
mod promise_replace;
use metadata::{AppliedMetadata, Restored, Usual};
pub use metadata::{
    ExtractionEntryMetadata, ExtractionMetadataItem, ExtractionMetadataReport,
    ExtractionPermissionsAction, ExtractionTimeAction,
};
#[cfg(target_os = "macos")]
pub use promise_replace::ReviewedPromiseReplacement;
#[cfg(test)]
pub(in crate::archive) use spool::decode_passes;
#[cfg(unix)]
use stage::StageHome;
use stage::{StageError, StageHomes};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExtractionSelection {
    All,
    /// Explicit directory records include their currently interpreted descendants.
    Entries(Vec<EntryId>),
    /// A complete selection whose descendants have already been expanded.
    ExactEntries(Vec<EntryId>),
}

#[derive(Clone, Debug)]
pub struct ExtractionLimits {
    pub stream: StreamLimits,
    pub max_path_depth: usize,
    pub max_path_bytes: usize,
    /// Aggregate stored names and collision keys, excluding bounded object overhead.
    pub max_plan_bytes: usize,
    /// Includes implicit parent directories as well as explicit archive entries.
    pub max_output_paths: usize,
}

/// Extraction is work the user starts and can cancel, so by default it has
/// no entry count, size or time limit; it stops only to keep the
/// destination's reserve, at most [`FREE_SPACE_RESERVE`], free. The plan is
/// built from the opened listing, which already bounds its memory. The path
/// depth and length limits stay: they refuse names no file system takes.
///
/// [`FREE_SPACE_RESERVE`]: super::FREE_SPACE_RESERVE
impl Default for ExtractionLimits {
    fn default() -> Self {
        Self {
            stream: StreamLimits::user_started(),
            max_path_depth: 64,
            max_path_bytes: 4096,
            max_plan_bytes: usize::MAX,
            max_output_paths: usize::MAX,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct PlannedExtractionEntry {
    pub entry_id: EntryId,
    /// Original resolved Unicode spelling; collision keys never rename this path.
    pub path: String,
    pub kind: EntryKind,
    pub size: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ExtractionPlan {
    pub snapshot_id: String,
    pub metadata_revision: String,
    pub entries: Vec<PlannedExtractionEntry>,
    pub total_bytes: u64,
    /// Keep counting known bytes for the budget even when they cannot
    /// serve as a denominator for the Mac progress sheet.
    #[cfg(target_os = "macos")]
    #[serde(skip)]
    incomplete_byte_total: bool,
    pub total_files: u64,
    pub output_paths: u64,
    /// Selected entries the layout leaves out: folders in a flat extraction,
    /// empty folders, and flat duplicates that Skip keeps out.
    pub skipped: Vec<SkippedOutput>,
    /// The only file or folder at the top of the output, when there is
    /// exactly one. A host can then extract into the parent folder without
    /// a wrapper folder, as Archive Utility and Explorer do.
    pub single_top_level: Option<String>,
    /// Selected AppleDouble members: macOS metadata stored as `._name`
    /// beside `name`, and what [`ExtractionOptions::apple_double`] does
    /// with each. A member kept as a `._` file is in `entries` too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub apple_double: Vec<AppleDoubleItem>,
    /// Outputs that get another name than in the archive. `entries` has the
    /// new paths.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed_names: Vec<ChangedName>,
    /// Every output path, files and folders, parents before children.
    #[serde(skip)]
    outputs: Vec<OutputNode>,
    #[serde(skip)]
    rules: NameRules,
    /// The numbers in the changed names, to go on from where something gets
    /// a name in the destination while the extraction runs.
    #[serde(skip)]
    numbers: Numbers,
}

impl ExtractionPlan {
    /// Planned paths, parents before children, with their optional archive entries.
    pub fn destinations(&self) -> impl Iterator<Item = (&str, bool, Option<EntryId>)> {
        self.outputs
            .iter()
            .map(|output| (output.path.as_str(), output.directory, output.entry))
    }
}

/// One file or folder that extraction writes, implicit parents included.
#[derive(Clone, Debug)]
struct OutputNode {
    path: String,
    directory: bool,
    /// Whether the last name of `path` is not the one in the archive.
    new_name: bool,
    /// The archive entry, or `None` for a folder that is only a parent.
    entry: Option<EntryId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtractionPhase {
    Checking,
    /// Reading the AppleDouble members the extraction involves, to learn
    /// which hold macOS metadata, before anything is planned or written.
    /// `completed_entries` and `total_entries` count the members, and
    /// `bytes_written` counts the bytes decoded to read them, with no
    /// total, since a solid archive decodes the files before them too.
    ReadingMetadata,
    Extracting,
    Finalizing,
}

#[derive(Clone, Debug, Serialize)]
pub struct ExtractionProgress {
    pub phase: ExtractionPhase,
    pub completed_entries: u64,
    pub total_entries: u64,
    pub bytes_written: u64,
    pub total_bytes: u64,
    pub current_entry: Option<EntryId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtractionStatus {
    Completed,
    Cancelled,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
pub struct IncompleteExtractionEntry {
    pub entry_id: EntryId,
    pub path: String,
    pub bytes_written: u64,
    /// The entry was replacing an existing file, which is unchanged. Its
    /// partial copy was removed unless a warning says it could not be.
    pub replacing: bool,
}

/// Whether the files created by an extraction carry the source archive's
/// "downloaded from the internet" mark.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadMarkOutcome {
    /// The source has no mark, or this system has no such mark.
    #[default]
    Absent,
    /// Everything created carries the source's mark: files and folders on
    /// macOS, files on Windows.
    Kept,
    /// The destination cannot store the mark, so the created files have none.
    NotStored,
    /// The source has a mark, and the user chose to leave it out.
    LeftOut,
}

#[derive(Clone, Debug, Serialize)]
pub struct ExtractionReport {
    /// Display path only; every filesystem operation retains native path objects.
    pub destination: String,
    pub destination_created: bool,
    pub status: ExtractionStatus,
    pub entries_planned: u64,
    /// Planned entries that are done: written, or skipped because of what
    /// exists or because they are damaged. Entries that the layout leaves out
    /// are only in `skipped`. A text uses [`Self::finished`], which does not
    /// count those that could not be read.
    pub completed_entries: Vec<EntryId>,
    /// Files written, including replacements and Keep Both copies.
    pub files_written: u64,
    /// Symbolic links and hard links created. A hard link the file system
    /// refused is written as a copy and counts as a file.
    pub links_created: u64,
    /// Directories below the destination root, including implicit parents.
    pub directories_created: u64,
    /// Existing directories that extraction wrote into.
    pub directories_merged: u64,
    /// Existing files that were replaced.
    pub replaced: Vec<ReplacedOutput>,
    /// Outputs written under another name because their path existed.
    pub kept_both: Vec<RenamedOutput>,
    /// Outputs written under another name because the destination cannot use
    /// the one in the archive.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed_names: Vec<ChangedName>,
    /// Entries whose names the archive has in an unknown encoding. On Linux a
    /// file gets the bytes that a TAR or a ZIP from Unix has, and is not one
    /// of these.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guessed_names: Vec<GuessedName>,
    /// How many entries were written below the destination although their path
    /// in the archive starts at the root of a disk, or without its empty, `.`
    /// and `..` parts.
    #[serde(skip_serializing_if = "is_zero")]
    pub relative_paths: u64,
    /// How many links that lead to a path from the top of a file system were
    /// written as relative links to the same place below the destination.
    #[serde(skip_serializing_if = "is_zero")]
    pub relative_links: u64,
    /// Where each entry was written, below the destination: files, links and
    /// folders that have an entry. Not in the JSON form, which names the
    /// outputs that differ from the archive.
    #[serde(skip)]
    pub outputs: Vec<String>,
    /// Optional Finder selection observed by the Mac worker before it returns.
    #[cfg(target_os = "macos")]
    #[serde(skip)]
    pub retained: Option<super::RetainedOutputs>,
    /// Outputs that were not written, and why.
    pub skipped: Vec<SkippedOutput>,
    /// What is wrong with the first entry that was left out while it was
    /// read, for a caller that needs every entry: a damaged one if there is
    /// one, or else one in a method that ArcForge does not read. The warnings
    /// have the reasons for all of them.
    #[serde(skip)]
    pub damage: Option<Box<ArchiveError>>,
    /// Where the archive itself is damaged, as a sentence that the warnings
    /// have too, when it can hold more of what was asked for than its list
    /// shows. What the list shows was extracted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive_damage: Option<String>,
    /// The data of the files that were written can be wrong, and nothing says
    /// which of them are: the damage is in the compressed stream around them,
    /// which has the only checksum. `archive_damage` has the reason.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub contents_in_doubt: bool,
    pub bytes_written: u64,
    /// The complete operation verified data for every entry it wrote.
    /// Skipped entries are not read. The JSON field name is historical.
    pub crc32_verified: bool,
    pub incomplete: Option<IncompleteExtractionEntry>,
    pub error: Option<ArchiveError>,
    pub download_mark: DownloadMarkOutcome,
    /// Applied metadata on completed outputs in preservation mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<ExtractionMetadataReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata_policy: Option<MetadataPolicy>,
    /// Problems that did not stop the extraction, as sentences.
    pub warnings: Vec<String>,
    /// What happened to each selected AppleDouble member: applied, kept
    /// as a `._` file, or neither and why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub apple_double: Vec<AppleDoubleOutcome>,
}

impl ExtractionReport {
    /// How many entries were left out because their data is damaged or
    /// cannot be read. The extraction finished, but it is not a full one.
    pub fn unread(&self) -> u64 {
        self.skipped
            .iter()
            .filter(|output| matches!(output.reason, SkipReason::Damaged | SkipReason::NotRead))
            .count() as u64
    }

    /// How many entries were asked for and are not in the result: those of
    /// [`Self::unread`], and those that ArcForge does not create, such as a
    /// device or a link that leads out of the destination. What the user
    /// chose to leave out does not count.
    pub fn left_out(&self) -> u64 {
        self.skipped
            .iter()
            .filter(|output| output.reason.is_missing())
            .count() as u64
    }

    /// Whether the extraction made a file, a folder or a link.
    pub fn wrote_something(&self) -> bool {
        self.files_written > 0 || self.links_created > 0 || self.directories_created > 0
    }

    /// How many entries are complete, and how many there were to extract, for
    /// a text. An entry that was left out is one of those to extract and is
    /// not complete, also when it was left out before the start.
    pub fn finished(&self) -> (u64, u64) {
        let missing: HashSet<EntryId> = self
            .skipped
            .iter()
            .filter(|output| output.reason.is_missing())
            .filter_map(|output| output.entry_id)
            .collect();
        let handled = self
            .completed_entries
            .iter()
            .filter(|id| missing.contains(id))
            .count() as u64;
        (
            self.completed_entries.len() as u64 - handled,
            self.entries_planned + (missing.len() as u64 - handled),
        )
    }

    /// Whether everything that was asked for could be taken out: no entry was
    /// left out because of its data or its path, and the archive was read to
    /// its end. [`Self::is_complete`] also says whether all of it was created.
    pub fn is_whole(&self) -> bool {
        self.status == ExtractionStatus::Completed
            && self.unread() == 0
            && !(self.skipped.iter()).any(|output| output.reason == SkipReason::UnsafePath)
            && self.archive_damage.is_none()
    }

    /// Whether the extraction finished with everything that was asked for.
    pub fn is_complete(&self) -> bool {
        self.is_whole() && self.left_out() == 0
    }

    /// Say in the warnings that the user wanted to be asked about the macOS
    /// metadata and could not be, and that `choice` was used. An extraction
    /// that had none of it needs no such note.
    pub fn could_not_ask_apple_double(&mut self, choice: AppleDoubleChoice) {
        if !self.apple_double.is_empty() {
            self.warnings.push(could_not_ask_apple_double(choice));
        }
    }
}

/// The note of [`ExtractionReport::could_not_ask_apple_double`].
pub fn could_not_ask_apple_double(choice: AppleDoubleChoice) -> String {
    format!(
        "ArcForge could not ask what to do with the macOS metadata. It was {}, the default on this system.",
        metadata_is(choice)
    )
}

/// What `choice` does with the metadata, after "it was" or "it will be".
fn metadata_is(choice: AppleDoubleChoice) -> &'static str {
    match choice {
        AppleDoubleChoice::Apply => "applied to the files",
        AppleDoubleChoice::Keep => "kept in ._ files",
        AppleDoubleChoice::Skip => "left out",
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde passes a reference.
fn is_zero(count: &u64) -> bool {
    *count == 0
}

/// Where extraction writes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// Create the destination directory. It must not exist yet.
    #[default]
    NewDirectory,
    /// Write into the destination, an existing directory.
    ExistingDirectory,
}

/// Who gets access to what an extraction writes (#1159). On Windows the
/// destination decides.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum OutputAccess {
    /// The permissions of the archive, less the umask, and those of any new
    /// file where the archive has none, as other programs give them.
    #[default]
    Usual,
    /// Only the owner: files get the mode 0600 and folders 0700.
    Private,
    /// As `Usual`, in a folder that is private itself: the owner can always
    /// read the files and remove the folders, because they are copied from
    /// there.
    Held,
}

/// How extraction lays out its output and treats paths that already exist.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtractionOptions {
    pub placement: Placement,
    /// Retain the individual new paths for a detailed preview. This has no
    /// effect on extraction, or on the machine-readable preview format.
    pub list_outputs: bool,
    /// Bind the first 500 file names to their open handles for Activity.
    /// A larger result falls back to the destination folder as a whole.
    #[cfg(target_os = "macos")]
    pub remember_files: bool,
    /// The Mac extraction sheet refuses a layout that would omit every
    /// requested folder. Check the effective plan after resolving metadata.
    #[cfg(target_os = "macos")]
    pub require_layout_output: bool,
    /// Refuse a password that the archive cannot have before the first
    /// output, with `WrongPassword` in place of a report, so that the caller
    /// can ask for another one. Without it a format with no check value
    /// shows a wrong password in what is already written.
    pub check_password: bool,
    /// Restore the exact permissions, whatever the umask is, and check and
    /// count them and the times on every output. Incompatible with
    /// [`OutputAccess::Private`] and [`Self::new_times`].
    pub preserve_metadata: bool,
    /// Who has access to the files and folders on Unix.
    pub access: OutputAccess,
    /// Leave the files the time of the extraction. Without it they get the
    /// time that the archive has, as from other programs.
    pub new_times: bool,
    /// Write every file directly into the destination, without the archive's
    /// folders.
    pub flatten: bool,
    /// Leave out folders that would stay empty.
    pub skip_empty_folders: bool,
    /// For a file whose path exists. `Merge` does not apply to files. In a
    /// flat extraction, Skip also keeps only the first of two entries with the
    /// same name.
    pub files: ConflictChoice,
    /// For a folder whose path exists. `Replace` and `KeepNewer` do not apply
    /// to folders.
    pub folders: ConflictChoice,
    /// For a name that the destination cannot hold, or that it takes for the
    /// name of another output. With `Change`, what exists under the new name
    /// is something else, so it is never replaced or written into: the output
    /// gets the next free number. Only Skip leaves such an output out.
    pub names: NameChoice,
    /// Choices for single output paths, as the preview lists them. They
    /// override `files` and `folders`.
    pub choices: BTreeMap<String, ConflictChoice>,
    /// Once the user confirms the full Mac output list, only a reviewed
    /// target can be replaced, even under a blanket replacement policy.
    #[cfg(target_os = "macos")]
    pub reviewed_outputs: bool,
    /// Per-path decisions for a particular archive entry and observed
    /// target. A later check must ask again if that target changes.
    #[cfg(target_os = "macos")]
    pub reviewed_targets: std::sync::Arc<BTreeMap<String, (Option<EntryId>, ObservedTarget)>>,
    /// What to do with AppleDouble members, the macOS metadata in a TAR
    /// from macOS tar. The default comes from the system; Apply is refused
    /// where macOS metadata cannot be stored.
    pub apple_double: AppleDoubleChoice,
    /// Write the output without the source's mark of a download. The system
    /// then does not check programs among the files before they run.
    pub leave_out_download_mark: bool,
    /// Give a file its name only when all of it is there. It is written under
    /// a hidden name in its folder, and one that a failure or a cancel leaves
    /// unfinished is removed. An extraction keeps such a file, because its
    /// data can be of use. A document that ArcForge makes, such as a mail
    /// file, is of no use in part.
    pub whole_files: bool,
    /// The entries of an [`ExtractionSelection::ExactEntries`] are what a
    /// filter or a folder took from the list. When the archive is damaged,
    /// its list can lack some of them, and the report says so. It does not
    /// for entries that were chosen one by one.
    pub selected_by_rule: bool,
}

impl Default for ExtractionOptions {
    fn default() -> Self {
        Self {
            placement: Placement::NewDirectory,
            list_outputs: false,
            #[cfg(target_os = "macos")]
            remember_files: false,
            #[cfg(target_os = "macos")]
            require_layout_output: false,
            check_password: false,
            preserve_metadata: false,
            access: OutputAccess::Usual,
            new_times: false,
            flatten: false,
            skip_empty_folders: false,
            files: ConflictChoice::Stop,
            folders: ConflictChoice::Merge,
            names: NameChoice::Change,
            choices: BTreeMap::new(),
            #[cfg(target_os = "macos")]
            reviewed_outputs: false,
            #[cfg(target_os = "macos")]
            reviewed_targets: Default::default(),
            apple_double: AppleDoubleChoice::default(),
            leave_out_download_mark: false,
            whole_files: false,
            selected_by_rule: false,
        }
    }
}

impl ExtractionOptions {
    /// Whether entries that a damaged archive's list lacks could belong to
    /// `selection`.
    fn may_lack_entries(
        &self,
        snapshot: &ArchiveSnapshot,
        selection: &ExtractionSelection,
    ) -> bool {
        match selection {
            ExtractionSelection::All => true,
            ExtractionSelection::Entries(ids) => ids
                .iter()
                .any(|&id| snapshot.entry(id).is_some_and(|entry| entry.is_directory)),
            ExtractionSelection::ExactEntries(_) => self.selected_by_rule,
        }
    }

    pub fn metadata_policy(&self, snapshot: &ArchiveSnapshot) -> Option<MetadataPolicy> {
        snapshot
            .capabilities()
            .format
            .metadata_policy(if self.preserve_metadata {
                MetadataOperation::ExtractWithMetadata
            } else {
                MetadataOperation::Extract
            })
    }

    /// Reconsider a decision whenever we encounter its target, including
    /// after writing a private stage and before publishing a link. A policy
    /// that proposed Create or Skip cannot authorize a new replacement.
    fn decide_at(
        &self,
        _planned: &str,
        choice: ConflictChoice,
        directory: bool,
        existing: &super::placement::Existing,
        time: ModifiedTime,
    ) -> Decision {
        let decision = decide(choice, directory, existing, time);
        #[cfg(target_os = "macos")]
        {
            let approved = self.reviewed_targets.get(_planned);
            if approved.is_some_and(|(_, target)| !target.matches(existing.observed))
                || (self.reviewed_outputs && decision == Decision::Replace && approved.is_none())
            {
                return decide(ConflictChoice::Stop, directory, existing, time);
            }
        }
        decision
    }

    /// The choice for what exists at an output's path.
    fn choice(&self, path: &str, directory: bool) -> ConflictChoice {
        self.choices
            .get(path)
            .copied()
            .unwrap_or(if directory { self.folders } else { self.files })
    }
}

/// An output that was not written.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SkippedOutput {
    /// The archive entry, or `None` for a folder that is only a parent.
    pub entry_id: Option<EntryId>,
    pub path: String,
    pub reason: SkipReason,
}

/// An output written under another name because its path existed.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RenamedOutput {
    /// The archive entry, or `None` for a folder that is only a parent.
    pub entry_id: Option<EntryId>,
    /// The path that existed.
    pub path: String,
    /// The path written instead.
    pub written: String,
}

/// An existing file that extraction replaced.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ReplacedOutput {
    pub entry_id: EntryId,
    pub path: String,
}

/// What extraction will do with an output whose path exists, or that the
/// layout leaves out.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum OutputAction {
    Merge,
    Replace,
    KeepBoth {
        written: String,
    },
    Skip {
        reason: SkipReason,
    },
    /// Stops the extraction until the path gets another choice.
    Blocked {
        reason: BlockReason,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PreviewItem {
    #[cfg(target_os = "macos")]
    #[serde(skip)]
    pub observed: Option<ObservedTarget>,
    /// The archive entry, or `None` for a folder that is only a parent.
    pub entry_id: Option<EntryId>,
    /// The output path, the key for a choice in `ExtractionOptions`.
    pub path: String,
    pub directory: bool,
    /// The item at `path` now, or `None` when the action comes from the
    /// layout or from a folder above.
    pub existing: Option<ExistingKind>,
    #[serde(flatten)]
    pub action: OutputAction,
}

/// A new output under the selected root, including implicit parent folders.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlannedCreation {
    pub entry_id: Option<EntryId>,
    /// The proposed path with any Keep Both choice on an ancestor applied.
    pub path: String,
    pub directory: bool,
}

/// What an extraction would do, checked against the destination as it is now.
/// The extraction checks every path again as it writes.
#[derive(Clone, Debug, Serialize)]
pub struct ExtractionPreview {
    pub snapshot_id: String,
    pub metadata_revision: String,
    pub destination: String,
    pub placement: Placement,
    /// Files and folders that do not exist yet and will be created.
    pub created: u64,
    /// Individual paths counted by `created` when requested by
    /// [`ExtractionOptions::list_outputs`]. Other actions stay in `items`.
    #[serde(skip)]
    pub creations: Vec<PlannedCreation>,
    /// Every other output: existing paths, outputs under a skipped folder,
    /// and outputs the layout leaves out.
    pub items: Vec<PreviewItem>,
    /// Items that stop the extraction until they get another choice.
    pub blocked: u64,
    /// Outputs that get another name than in the archive.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed_names: Vec<ChangedName>,
    /// See [`ExtractionReport::guessed_names`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guessed_names: Vec<GuessedName>,
    /// See [`ExtractionReport::relative_paths`].
    #[serde(skip_serializing_if = "is_zero")]
    pub relative_paths: u64,
    pub total_bytes: u64,
    /// Per-entry metadata for outputs that will be written in preservation mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Vec<ExtractionMetadataItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata_policy: Option<MetadataPolicy>,
    /// See [`ExtractionPlan::single_top_level`].
    pub single_top_level: Option<String>,
    /// What the extraction cannot do as asked, such as replacing items in a
    /// folder where no protected stage can be made.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// What the extraction does with each selected AppleDouble member,
    /// checked against the destination as it is now.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub apple_double: Vec<AppleDoubleItem>,
}

/// Preflight visits parents first. After the layout skips, every action in
/// the walk consumes one output in that same order. Move the remaining
/// names into the preview on the worker, without a second filesystem walk.
fn proposed_creations(
    outputs: Vec<OutputNode>,
    actions: &[PreviewItem],
    mut check: impl FnMut() -> Result<(), ArchiveError>,
) -> Result<Vec<PlannedCreation>, ArchiveError> {
    let mut renamed = HashMap::new();
    let mut actions = actions.iter().peekable();
    let mut creations = Vec::with_capacity(outputs.len().saturating_sub(actions.len()));
    for node in outputs {
        check()?;
        if let Some(item) = actions.next_if(|item| item.path == node.path) {
            if item.directory
                && let OutputAction::KeepBoth { written } = &item.action
            {
                renamed.insert(item.path.as_str(), written.as_str());
            }
            continue;
        }
        let path = if renamed.is_empty() {
            node.path
        } else {
            written_path(&node.path, &renamed)
        };
        creations.push(PlannedCreation {
            entry_id: node.entry,
            path,
            directory: node.directory,
        });
    }
    debug_assert!(actions.next().is_none());
    Ok(creations)
}

impl ExtractionPreview {
    /// [`ExtractionReport::could_not_ask_apple_double`] before anything is
    /// written.
    pub fn cannot_ask_apple_double(&mut self, choice: AppleDoubleChoice) {
        if !self.apple_double.is_empty() {
            self.warnings.push(format!(
                "ArcForge cannot ask here what to do with the macOS metadata. It will be {}, the default on this system.",
                metadata_is(choice)
            ));
        }
    }
}

/// Validate the complete selection without touching the destination filesystem.
/// A plan is descriptive; `extract_archive` always prepares its own fresh plan.
pub fn plan_extraction(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
) -> Result<ExtractionPlan, ArchiveError> {
    plan_with_apple_double(
        snapshot,
        selection,
        AppleDoubleChoice::default(),
        limits,
        cancel,
    )
}

/// Validate selected output paths from archive metadata alone. Keep sidecar
/// entries in this preliminary plan and defer all reads and password checks.
pub fn plan_extraction_paths(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
) -> Result<ExtractionPlan, ArchiveError> {
    prepare_plan(
        &Below::of(snapshot, selection, NameChoice::Change).snapshot,
        selection,
        limits,
        cancel,
        Instant::now(),
        Layout {
            apple_double: AppleDoubleChoice::Keep,
            defer_password: true,
            change_names: true,
            ..Layout::default()
        },
    )
}

/// The paths of every entry in another archive. That keeps the names of this
/// one, and only a second entry with the same path gets a number.
pub(super) fn plan_conversion_paths(
    snapshot: &ArchiveSnapshot,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
) -> Result<ExtractionPlan, ArchiveError> {
    prepare_plan(
        &Below::in_archive(snapshot).snapshot,
        &ExtractionSelection::All,
        limits,
        cancel,
        Instant::now(),
        Layout {
            apple_double: AppleDoubleChoice::Keep,
            defer_password: true,
            change_names: true,
            rules: NameRules::IN_ARCHIVE,
            ..Layout::default()
        },
    )
}

/// [`plan_extraction`] with `apple_double` deciding what AppleDouble
/// members become.
pub(crate) fn plan_with_apple_double(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    apple_double: AppleDoubleChoice,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
) -> Result<ExtractionPlan, ArchiveError> {
    let started = Instant::now();
    let below = Below::of(snapshot, selection, NameChoice::Change);
    let snapshot = &*below.snapshot;
    let layout = Layout {
        apple_double,
        change_names: true,
        ..Layout::default()
    };
    let Selected { selection, .. } = apple_double_selection(
        snapshot,
        selection,
        layout,
        limits,
        cancel,
        started,
        &mut |_| {},
        None,
    )?;
    let plan = prepare_plan(snapshot, &selection, limits, cancel, started, layout)?;
    let mut stream_limits = limits.stream.clone();
    stream_limits.operation_timeout = stream_limits
        .operation_timeout
        .saturating_sub(started.elapsed());
    let mut stream = begin_stream(snapshot, &stream_limits, cancel)?;
    stream.preflight_entries(&mut plan.entries.iter().map(|entry| entry.entry_id))?;
    stream.finish()?;
    check_job(started, limits, cancel)?;
    Ok(plan)
}

/// Publish one verified regular entry at a new caller-supplied filename.
/// The entry's interpreted path does not participate in placement.
pub fn export_entry(
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    view_revision: &str,
    destination: &Path,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    warnings: &mut Vec<String>,
) -> Result<StreamedEntry, ArchiveError> {
    export_entry_to(
        snapshot,
        entry,
        view_revision,
        EntryExportTarget::New(destination),
        None,
        limits,
        cancel,
        &mut |_| {},
        warnings,
    )
}

/// The file that the user named in a save panel. The panel asks before it
/// gives the name of a file that exists, and that file alone is replaced.
#[derive(Debug)]
pub struct ChosenFile {
    path: PathBuf,
    existing: Existing,
}

/// What had the name when the panel closed.
#[derive(Debug)]
enum Existing {
    Nothing,
    File(Handle),
    Link,
}

impl ChosenFile {
    /// A file that must not exist yet.
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            existing: Existing::Nothing,
        }
    }

    /// Look at what is there as soon as the panel closes.
    pub fn after_panel(path: PathBuf) -> Result<Self, ArchiveError> {
        let existing = match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                refuse_second_name(&path)?;
                Existing::File(Handle::from_path(&path)?)
            }
            // The export says where it leads if that is the archive.
            Ok(metadata) if metadata.is_symlink() => Existing::Link,
            Ok(_) => return Err(not_a_file()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Existing::Nothing,
            Err(error) => return Err(error.into()),
        };
        Ok(Self { path, existing })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn not_a_file() -> ArchiveError {
    ArchiveError::InvalidDestination("only a regular file can be replaced".into())
}

/// Refuse to replace a file that the disk finds at `path` and that has another
/// name. The question of the panel did not say which file it is.
fn refuse_second_name(path: &Path) -> Result<(), ArchiveError> {
    let target = DestinationParent::open_file(path, "choose a file name")?;
    match target.leaf.to_str() {
        Some(name) if disk_names::is_another(&target.parent, name) => {
            Err(ArchiveError::InvalidDestination(format!(
                "{} is the short name of another file there; choose another name",
                Quoted(name)
            )))
        }
        _ => Ok(()),
    }
}

/// [`export_entry`] to the file that a save panel gave, with progress. The
/// file is never one that the archive is read from.
#[allow(clippy::too_many_arguments)]
pub(super) fn export_entry_to_chosen(
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    view_revision: &str,
    chosen: ChosenFile,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(StreamProgress),
    warnings: &mut Vec<String>,
) -> Result<StreamedEntry, ArchiveError> {
    let replaces = match chosen.existing {
        Existing::Nothing => None,
        Existing::File(file) => {
            SourceFiles::of(snapshot).refuse(file.as_file())?;
            Some(file)
        }
        Existing::Link => {
            SourceFiles::of(snapshot).refuse_path(&chosen.path)?;
            return Err(not_a_file());
        }
    };
    export_entry_to(
        snapshot,
        entry,
        view_revision,
        EntryExportTarget::New(&chosen.path),
        replaces,
        limits,
        cancel,
        progress,
        warnings,
    )
}

enum EntryExportTarget<'a> {
    New(&'a Path),
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    Mc(McTemporaryOutput),
}

/// `replaces` is the file that a new one may take the name of.
#[allow(clippy::too_many_arguments)]
fn export_entry_to(
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    view_revision: &str,
    destination: EntryExportTarget<'_>,
    replaces: Option<Handle>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(StreamProgress),
    warnings: &mut Vec<String>,
) -> Result<StreamedEntry, ArchiveError> {
    export_checked(
        (snapshot, entry, view_revision),
        (destination, replaces),
        limits,
        cancel,
        progress,
        warnings,
    )
    .map_err(|error| snapshot.or_changed(error))
}

fn export_checked(
    (snapshot, entry, view_revision): (&ArchiveSnapshot, EntryId, &str),
    (destination, replaces): (EntryExportTarget<'_>, Option<Handle>),
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(StreamProgress),
    warnings: &mut Vec<String>,
) -> Result<StreamedEntry, ArchiveError> {
    let started = Instant::now();
    cancel.check()?;
    verify_view_revision(snapshot, view_revision)?;
    snapshot.check_entry(EntryAccess::Extract, entry)?;
    let member = snapshot
        .entry(entry)
        .ok_or(ArchiveError::EntryNotFound(entry))?;
    if member.kind != EntryKind::File {
        return Err(ArchiveError::Unsupported(
            "entry export requires a regular file".into(),
        ));
    }

    // A hard link records no size: the data and its size are its file's.
    let recorded_size = match &member.link {
        Some(EntryLink::HardLink { source } | EntryLink::Copy { source }) => snapshot
            .entry(*source)
            .ok_or(ArchiveError::EntryNotFound(*source))?
            .recorded_size(),
        _ => member.recorded_size(),
    };

    let new_target;
    let target = match &destination {
        EntryExportTarget::New(path) => {
            new_target = DestinationParent::open_file(path, "entry export requires a new file")?;
            #[cfg(windows)]
            if reserved_device_name(&new_target.leaf.to_string_lossy()) {
                return Err(ArchiveError::InvalidDestination(
                    "entry export requires a regular filename, not a Windows device name".into(),
                ));
            }
            if let Some(existing) = &replaces {
                verify_named_file(&new_target.parent, Path::new(&new_target.leaf), existing)
                    .map_err(|_| ArchiveError::DestinationChanged)?;
            } else {
                match new_target.parent.symlink_metadata(&new_target.leaf) {
                    Ok(_) => return Err(new_target.exists_error()),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
            &new_target
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        EntryExportTarget::Mc(host) => host.review_empty()?,
    };
    let mut stream_limits = limits.clone();
    stream_limits.operation_timeout = limits.operation_timeout.saturating_sub(started.elapsed());
    let mut stream = begin_stream(snapshot, &stream_limits, cancel)?;
    let mark = stream.download_mark()?;
    let homes = StageHomes::new(&target.parent_path);
    let (stage, mut file) = ReplacementStage::new(
        &target.parent,
        &target.parent_path,
        &homes,
        (true, super::destination::NEW_FILE),
    )
    .map_err(|error| match error {
        StageError::Unavailable(reason) => ArchiveError::Unsupported(format!(
            "{reason}. Save the file to a folder that only you can change, and move it from there"
        )),
        StageError::Io(error) => error.into(),
    })?;
    let mut moved = false;
    let result = (|| {
        let (directory, leaf) = stage.location(&target.parent);
        if let Some(mark) = &mark {
            mark.set_on_export_stage(&file, directory, leaf)?;
        }
        if let Some(size) = recorded_size {
            // The MC copy-out writes the stage and then MC's own file, both
            // in MC's temporary folder.
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            let size = if matches!(destination, EntryExportTarget::Mc(_)) {
                size.saturating_mul(2)
            } else {
                size
            };
            free_space::check_needed(free_space::volume_space(&file), size)?;
        }
        let copied = copy_export_payload(&mut *stream, member, recorded_size, &mut file, progress)?;
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let EntryExportTarget::Mc(host) = &destination {
            use std::io::{Seek as _, SeekFrom};
            file.seek(SeekFrom::Start(0))?;
            let check = || {
                cancel.check()?;
                if started.elapsed() >= limits.operation_timeout {
                    return Err(ArchiveError::LimitExceeded("entry export timeout".into()));
                }
                Ok(())
            };
            host.copy_verified(
                &mut file,
                copied.bytes_written,
                mark.as_ref(),
                check,
                || stream.finish().map(|_| ()),
                warnings,
            )?;
            return Ok(copied);
        }
        #[cfg(target_os = "macos")]
        if let Some(acl) = arcforge_platform_fs::inherited_acl(&target.parent, false)? {
            acl.apply(&file)?;
        }
        crate::durable::sync_all(&file)?;
        stream.finish()?;
        target.verify_parent()?;
        stage
            .verify(&target.parent)
            .map_err(|_| ArchiveError::DestinationChanged)?;
        let expected = Handle::from_file(file.try_clone()?.into_std())?;
        verify_named_file(directory, leaf, &expected)
            .map_err(|_| ArchiveError::DestinationChanged)?;
        cancel.check()?;
        if started.elapsed() >= limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded("entry export timeout".into()));
        }
        let publication = if let Some(existing) = replaces {
            verify_named_file(&target.parent, Path::new(&target.leaf), &existing)
                .map_err(|_| ArchiveError::DestinationChanged)?;
            // Windows does not replace a file that is open.
            drop(existing);
            #[cfg(windows)]
            let renamed = match target.leaf.to_str() {
                Some(name) => arcforge_platform_fs::replace_open_file(&file, &target.parent, name),
                None => Err(io::Error::from(io::ErrorKind::InvalidFilename)),
            };
            #[cfg(not(windows))]
            let renamed = directory.rename(leaf, &target.parent, &target.leaf);
            renamed.map_err(ArchiveError::from)
        } else {
            publish_export(target, directory, leaf, &file)
        };
        moved = publication.is_ok();
        let confirmed =
            verify_named_file(&target.parent, Path::new(&target.leaf), &expected).is_ok();
        if confirmed {
            // A filesystem can lose its response after publishing the name.
            moved = true;
        } else {
            #[cfg(windows)]
            if !moved && verify_named_file(directory, leaf, &expected).is_err() {
                moved = true;
                warnings.push(
                    "Could not confirm the staged entry's name after publication failed.".into(),
                );
                return Err(ArchiveError::DestinationChanged);
            }
            publication?;
            return Err(ArchiveError::DestinationChanged);
        }
        target.verify_parent()?;
        if let Err(error) = target.sync_parent() {
            warnings.push(format!(
                "Could not flush the published entry's folder: {error}"
            ));
        }
        Ok(copied)
    })();
    finish_replacement_stage(&stage, &target.parent, &file, !moved, warnings);
    result
}

fn copy_export_payload(
    stream: &mut dyn EntryStream,
    member: &ArchiveEntry,
    recorded_size: Option<u64>,
    file: &mut File,
    progress: &mut dyn FnMut(StreamProgress),
) -> Result<StreamedEntry, ArchiveError> {
    let volume = file.try_clone()?;
    let copied = stream.copy_entry(member.id, &mut SpaceGuard::new(file, volume), progress)?;
    // A check the entry records must have been verified. A provider whose
    // format has no checksum can still export the complete entry.
    if !copied.crc32_verified && !member.container.checksums.is_empty() {
        return Err(ArchiveError::Unsupported(
            "the provider did not verify the entry CRC".into(),
        ));
    }
    if copied.entry_id != member.id
        || recorded_size.is_some_and(|size| size != copied.bytes_written)
    {
        return Err(ArchiveError::InvalidArchive(
            "the exported record did not match the inventory".into(),
        ));
    }
    Ok(copied)
}

#[cfg(windows)]
pub struct VirtualEntryFile {
    file: File,
    _folder: super::temporary::PrivateFolder,
}

#[cfg(windows)]
impl io::Read for VirtualEntryFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.file.read(buffer)
    }
}

#[cfg(windows)]
impl io::Seek for VirtualEntryFile {
    fn seek(&mut self, position: io::SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}

/// Check and copy one regular file into a handle whose path is never offered
/// to an OLE recipient. A byte stream cannot preserve a download mark.
#[cfg(windows)]
pub fn export_unmarked_virtual_file(
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(VirtualEntryFile, u64), ArchiveError> {
    use cap_std::fs::OpenOptionsExt as _;

    use super::temporary::{Sensitivity, process_session};

    snapshot.check_entry(EntryAccess::Extract, entry)?;
    let member = snapshot
        .entry(entry)
        .ok_or(ArchiveError::EntryNotFound(entry))?;
    if member.kind != EntryKind::File || member.link.is_some() {
        return Err(ArchiveError::Unsupported(
            "a virtual file requires a regular archive entry".into(),
        ));
    }
    let mut stream = begin_stream(snapshot, limits, cancel)?;
    if stream.download_mark()?.is_some() {
        return Err(ArchiveError::Unsupported(
            "the archive's download mark requires a file drop".into(),
        ));
    }
    stream.preflight_entries(&mut std::iter::once(entry))?;
    let folder = process_session()
        .map_err(|error| ArchiveError::Io(error.to_string()))?
        .private_folder("virtual-file", Sensitivity::Sensitive)?;
    let mut file = folder.dir().open_with(
        "payload",
        OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .share_mode(0),
    )?;
    let recorded_size = member.recorded_size();
    if let Some(size) = recorded_size {
        free_space::check_needed(free_space::volume_space(&file), size)?;
    }
    let copied = copy_export_payload(&mut *stream, member, recorded_size, &mut file, &mut |_| {})?;
    stream.finish()?;
    cancel.check()?;
    Ok((
        VirtualEntryFile {
            file,
            _folder: folder,
        },
        copied.bytes_written,
    ))
}

/// Give the staged `file`, `leaf` in `directory`, the name of `target`,
/// which nothing may have.
fn publish_export(
    target: &DestinationParent,
    _directory: &Dir,
    _leaf: &str,
    file: &File,
) -> Result<(), ArchiveError> {
    // Windows does not open the file again while it is staged.
    #[cfg(windows)]
    {
        arcforge_platform_fs::publish_open_file(file, &target.parent, &target.leaf).map_err(
            |error| match error.kind() {
                io::ErrorKind::AlreadyExists => target.exists_error(),
                _ => error.into(),
            },
        )
    }
    #[cfg(not(windows))]
    {
        let held = file.try_clone()?.into_std();
        move_new(_directory, Path::new(_leaf), &held, target)
    }
}

fn check_job(
    started: Instant,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    cancel.check()?;
    if started.elapsed() >= limits.stream.operation_timeout {
        return Err(ArchiveError::LimitExceeded(
            "extraction operation time".into(),
        ));
    }
    Ok(())
}

fn selected_ids(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    started: Instant,
) -> Result<BTreeSet<EntryId>, ArchiveError> {
    let mut ids = BTreeSet::new();
    match selection {
        ExtractionSelection::All => {
            for entry in &snapshot.entries {
                check_job(started, limits, cancel)?;
                ids.insert(entry.id);
            }
        }
        ExtractionSelection::Entries(requested) | ExtractionSelection::ExactEntries(requested) => {
            if requested.is_empty() {
                return Err(ArchiveError::Unsupported(
                    "no entries selected for extraction".into(),
                ));
            }
            if requested.len() as u64 > limits.stream.max_entries {
                return Err(ArchiveError::LimitExceeded("selected entry count".into()));
            }
            let mut prefixes = BTreeSet::new();
            for &id in requested {
                check_job(started, limits, cancel)?;
                let entry = entry_by_id(snapshot, id)?;
                ids.insert(id);
                if matches!(selection, ExtractionSelection::Entries(_))
                    && entry.kind == EntryKind::Directory
                {
                    prefixes.insert(format!("{}/", entry.name.display.trim_end_matches('/')));
                }
            }
            // Disjoint lexical prefix intervals avoid a selected-folders × entries scan.
            let mut disjoint = BTreeSet::<String>::new();
            for prefix in prefixes {
                check_job(started, limits, cancel)?;
                if disjoint
                    .last()
                    .is_none_or(|parent| !prefix.starts_with(parent))
                {
                    disjoint.insert(prefix);
                }
            }
            if !disjoint.is_empty() {
                for entry in &snapshot.entries {
                    check_job(started, limits, cancel)?;
                    if disjoint
                        .range(..=entry.name.display.clone())
                        .next_back()
                        .is_some_and(|prefix| entry.name.display.starts_with(prefix))
                    {
                        ids.insert(entry.id);
                    }
                }
            }
        }
    }
    if ids.len() as u64 > limits.stream.max_entries {
        return Err(ArchiveError::LimitExceeded("selected entry count".into()));
    }
    Ok(ids)
}

/// The selected entries a later selected entry with the same path replaces,
/// in an archive whose later entries replace earlier ones. Each has whether both
/// are folders, which is one folder that comes again, and nothing that is left out.
fn superseded(
    snapshot: &ArchiveSnapshot,
    ids: &BTreeSet<EntryId>,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    started: Instant,
) -> Result<HashMap<EntryId, bool>, ArchiveError> {
    let mut superseded = HashMap::new();
    if !snapshot.session.later_entries_replace() {
        return Ok(superseded);
    }
    let mut latest = HashMap::<&str, EntryId>::new();
    for &id in ids {
        check_job(started, limits, cancel)?;
        let entry = entry_by_id(snapshot, id)?;
        let path = entry.name.display.trim_end_matches('/');
        if let Some(earlier) = latest.insert(path, id) {
            superseded.insert(earlier, false);
        }
    }
    for (id, same_folder) in &mut superseded {
        let entry = entry_by_id(snapshot, *id)?;
        let last = latest[entry.name.display.trim_end_matches('/')];
        *same_folder = entry.is_directory && entry_by_id(snapshot, last)?.is_directory;
    }
    Ok(superseded)
}

fn entry_by_id(snapshot: &ArchiveSnapshot, id: EntryId) -> Result<&ArchiveEntry, ArchiveError> {
    snapshot.entry(id).ok_or(ArchiveError::EntryNotFound(id))
}

struct PathNode {
    spelling: String,
    directory: bool,
    owner: EntryId,
    explicit: bool,
    /// Its path in the archive, when an extraction that gives names in the
    /// order of the entries writes it to another one.
    archived: Option<Box<ArchivePath>>,
    /// Whether `owner` is a folder with another path in the archive, which
    /// the destination takes for this one.
    merged_owner: bool,
}

/// The layout options that change the planned paths.
#[derive(Clone, Copy, Default)]
struct Layout<'a> {
    // The Mac sheet counts the paths examined before the totals are known.
    #[cfg(target_os = "macos")]
    checked: Option<&'a dyn Fn(usize, bool)>,
    flatten: bool,
    skip_empty_folders: bool,
    /// Resolves two entries with the same flat name: Skip keeps the first.
    /// Where the archive's names are kept, Keep Both numbers the later ones.
    duplicates: ConflictChoice,
    /// Keep makes AppleDouble members outputs.
    apple_double: AppleDoubleChoice,
    defer_password: bool,
    /// What the destination does with names.
    rules: NameRules,
    /// The folder that is written into, when it exists already.
    existing: Option<&'a Path>,
    /// Whether an output may get another name than in the archive.
    change_names: bool,
    /// Whether the extraction may write the entries as it reads them, before
    /// it knows all names.
    may_stream: bool,
}

impl<'a> Layout<'a> {
    /// The layout for an extraction to `destination`.
    fn at(destination: &'a Path, options: &'a ExtractionOptions) -> Self {
        Self {
            rules: NameRules::at(destination, options.placement),
            existing: (options.placement == Placement::ExistingDirectory).then_some(destination),
            may_stream: streaming::options_refuse(options).is_none(),
            ..Self::from(options)
        }
    }

    /// Whether the names for `selection` are given in the order of the
    /// entries, as [`extract_archive_streaming`] gives them.
    fn in_order(&self, snapshot: &ArchiveSnapshot, selection: &ExtractionSelection) -> bool {
        self.may_stream
            && self.change_names
            && *selection == ExtractionSelection::All
            && snapshot.capabilities().provider == super::tar::TAR_PROVIDER
    }
}

impl From<&ExtractionOptions> for Layout<'_> {
    fn from(options: &ExtractionOptions) -> Self {
        Self {
            #[cfg(target_os = "macos")]
            checked: None,
            flatten: options.flatten,
            skip_empty_folders: options.skip_empty_folders,
            duplicates: options.files,
            apple_double: options.apple_double,
            defer_password: false,
            rules: NameRules::default(),
            existing: None,
            change_names: options.names == NameChoice::Change,
            may_stream: false,
        }
    }
}

/// An entry that was written under a name that ArcForge had to guess, because
/// the archive does not say the encoding or has two names (#1156).
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct GuessedName {
    pub entry_id: EntryId,
    /// The name as it was read.
    pub path: String,
    /// The encoding it was read in. `None` for a name that is shown with the
    /// numbers of its bytes.
    pub encoding: Option<FilenameEncoding>,
    /// The two headers of a ZIP entry have different names. This is the one of
    /// the central directory, which other programs take.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub two_names: bool,
}

impl GuessedName {
    fn of(entry: &ArchiveEntry) -> Option<Self> {
        (entry.name.state != NameState::Resolved).then(|| Self {
            entry_id: entry.id,
            path: entry.name.display.clone(),
            encoding: entry.name.encoding,
            two_names: entry.name.state == NameState::Conflict,
        })
    }
}

/// Which of the names of a ZIP entry is the one that the list shows.
fn shown_representation(name: &NameResolution) -> NameCandidateId {
    let shown = |candidate: &&NameCandidate| candidate.display == name.display;
    name.candidates.iter().find(shown).map_or_else(
        || NameCandidateId::CentralRaw(name.encoding.unwrap_or(FilenameEncoding::Cp437)),
        |candidate| candidate.id,
    )
}

/// What to say about names that were guessed: how many there are, why, and how
/// they were read.
pub fn guessed_names_text(names: &[GuessedName]) -> Option<String> {
    let (two_names, unknown): (Vec<_>, Vec<_>) = names.iter().partition(|name| name.two_names);
    let mut text = Vec::new();
    if let Some(first) = unknown.first() {
        let count = unknown.len();
        let noun = if count == 1 { "filename" } else { "filenames" };
        let how = match first.encoding {
            Some(encoding) if unknown.iter().all(|name| name.encoding == first.encoding) => {
                format!("ArcForge used {}.", encoding.codec().label)
            }
            _ => "ArcForge used the names shown in the list.".to_owned(),
        };
        text.push(format!(
            "The archive does not specify the encoding for {count} {noun}. {how}"
        ));
    }
    match two_names.len() {
        0 => {}
        1 => text.push(
            "1 entry has two different names in the archive. The one that the list shows was used."
                .to_owned(),
        ),
        count => text.push(format!(
            "{count} entries have two different names in the archive. The ones that the list shows were used."
        )),
    }
    (!text.is_empty()).then(|| text.join(" "))
}

/// An archive with the paths its entries have below a destination.
struct Below<'a> {
    snapshot: Cow<'a, ArchiveSnapshot>,
    /// The entries whose path in the archive is another one.
    changed: HashSet<EntryId>,
    /// The entries whose name the archive has in an encoding that it does not
    /// say, and that is taken as it is shown.
    guessed: Vec<GuessedName>,
}

impl<'a> Below<'a> {
    /// The paths of `snapshot`, brought below the destination unless `names`
    /// asks for those of the archive. One that leads out of the destination
    /// stays and is refused by the plan.
    ///
    /// The archive is used as it is when no entry of `selection` has another
    /// path. Otherwise its list is copied without what an extraction does not
    /// read, which is most of it.
    fn of(
        snapshot: &'a ArchiveSnapshot,
        selection: &ExtractionSelection,
        names: NameChoice,
    ) -> Self {
        Self::new(snapshot, selection, names, true)
    }

    /// The paths that all entries get in another archive. There a name has to
    /// be text, and one that is not known stops the work.
    fn in_archive(snapshot: &'a ArchiveSnapshot) -> Self {
        let all = &ExtractionSelection::All;
        Self::new(snapshot, all, NameChoice::Change, false)
    }

    fn new(
        snapshot: &'a ArchiveSnapshot,
        selection: &ExtractionSelection,
        names: NameChoice,
        on_disk: bool,
    ) -> Self {
        let mut changed = HashMap::new();
        let mut ids = HashSet::new();
        let mut guessed = Vec::new();
        let provider = &*snapshot.capabilities().provider;
        if names == NameChoice::Change {
            let mut look = |entry: &ArchiveEntry| {
                // A representation that the user chose and that is not there
                // is no guess. The plan refuses it.
                let chosen = snapshot.policy.choice_for(entry.id).representation;
                let on_disk =
                    on_disk && (chosen.is_none() || entry.name.state == NameState::Resolved);
                let native = if on_disk {
                    planned_name(entry, provider)
                } else {
                    None
                };
                if on_disk && native.is_none() {
                    guessed.extend(GuessedName::of(entry));
                }
                let shown = native.as_deref().unwrap_or(&entry.name.display);
                if let Some(below) = relative_path(shown, entry.kind) {
                    ids.insert(entry.id);
                    changed.insert(entry.id, below);
                } else if let Some(name) = native {
                    changed.insert(entry.id, name);
                } else if on_disk && entry.name.state != NameState::Resolved {
                    changed.insert(entry.id, entry.name.display.clone());
                }
            };
            match selection {
                // One item of many, as a drag asks for.
                ExtractionSelection::ExactEntries(ids) => ids
                    .iter()
                    .filter_map(|&id| snapshot.entry(id))
                    .for_each(look),
                _ => snapshot.entries.iter().for_each(&mut look),
            }
        }
        if changed.is_empty() {
            return Self {
                snapshot: Cow::Borrowed(snapshot),
                changed: ids,
                guessed,
            };
        }
        let entries = (snapshot.entries.iter())
            .map(|entry| {
                let name = changed.remove(&entry.id);
                let chosen = snapshot.policy.choice_for(entry.id).representation;
                let known = on_disk && name.is_some() && chosen.is_none();
                let mut entry =
                    entry.for_extraction(name.unwrap_or_else(|| entry.name.display.clone()));
                if known {
                    entry.name.state = NameState::Resolved;
                }
                entry
            })
            .collect();
        let mut named = snapshot.with_entries(entries);
        // The reader refuses an entry with two names until one is chosen. The
        // extraction takes the one that the list shows.
        for id in guessed.iter().filter(|name| name.two_names) {
            if let Some(entry) = snapshot.entry(id.entry_id) {
                let choice = FilenameChoice {
                    representation: Some(shown_representation(&entry.name)),
                    ..FilenameChoice::default()
                };
                named.policy.entries.insert(id.entry_id, choice);
            }
        }
        Self {
            snapshot: Cow::Owned(named),
            changed: ids,
            guessed,
        }
    }

    /// `report` with the number of its entries that have a changed path, and
    /// with the names that were guessed.
    fn counted(&self, mut report: ExtractionReport) -> ExtractionReport {
        report.relative_paths = written_below(&self.changed, &report);
        report.guessed_names.clone_from(&self.guessed);
        report
    }

    /// How many entries of `plan` would be written under a changed path when
    /// `items` get their actions.
    fn planned(&self, plan: &ExtractionPlan, items: &[PreviewItem]) -> u64 {
        if self.changed.is_empty() {
            return 0;
        }
        let left_out: HashSet<EntryId> = (items.iter())
            .filter(|item| matches!(item.action, OutputAction::Skip { .. }))
            .filter_map(|item| item.entry_id)
            .collect();
        (plan.entries.iter())
            .map(|entry| entry.entry_id)
            .filter(|id| self.changed.contains(id) && !left_out.contains(id))
            .count() as u64
    }
}

/// How many of the entries `changed` are written in `report`.
fn written_below(changed: &HashSet<EntryId>, report: &ExtractionReport) -> u64 {
    if changed.is_empty() {
        return 0;
    }
    let left_out: HashSet<EntryId> = (report.skipped.iter())
        .filter_map(|output| output.entry_id)
        .collect();
    (report.completed_entries.iter())
        .filter(|id| changed.contains(id) && !left_out.contains(id))
        .count() as u64
}

/// Whether `entry` has another path below a folder than in the archive.
pub(super) fn has_relative_name(entry: &ArchiveEntry) -> bool {
    relative_name(entry).is_some()
}

/// The name of `entry` below a destination, when it is not that of the archive.
fn relative_name(entry: &ArchiveEntry) -> Option<String> {
    relative_path(&entry.name.display, entry.kind)
}

fn relative_path(name: &str, kind: EntryKind) -> Option<String> {
    let directory = kind == EntryKind::Directory;
    let path = if directory {
        name.strip_suffix('/').unwrap_or(name)
    } else {
        name
    };
    let below = below_destination(path, directory)?;
    match &*below {
        // A file without a name has none below the destination either.
        "" if !directory => None,
        "" if !matches!(path, "" | ".") => Some("./".to_owned()),
        "" => None,
        below if below == path => None,
        below if directory => Some(format!("{below}/")),
        below => Some(below.to_owned()),
    }
}

/// The outputs of `selection` with their paths. Where the archive's names
/// cannot be used and `layout` allows others, the plan lists the new ones.
fn prepare_plan(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    started: Instant,
    mut layout: Layout<'_>,
) -> Result<ExtractionPlan, ArchiveError> {
    loop {
        let plan = plan_names(snapshot, selection, limits, cancel, started, layout)?;
        let Some(destination) = layout.existing else {
            return Ok(plan);
        };
        let rules = layout.rules.with_folders_in(
            destination,
            plan.outputs
                .iter()
                .map(|node| (&*node.path, node.directory)),
            || check_job(started, limits, cancel),
        )?;
        if rules == layout.rules {
            return Ok(plan);
        }
        // Rules only get stricter, so this ends.
        layout.rules = rules;
    }
}

/// The plan by the rules of `layout`. Most archives have only names that the
/// destination can use, and need no second pass.
fn plan_names(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    started: Instant,
    layout: Layout<'_>,
) -> Result<ExtractionPlan, ArchiveError> {
    let in_order = layout.in_order(snapshot, selection);
    let build = |names| build_plan(snapshot, selection, limits, cancel, started, layout, names);
    let names = if in_order {
        PlanNames::InOrder
    } else {
        PlanNames::OwnFirst
    };
    match build(PlanNames::Archive) {
        Err(ArchiveError::UnsafeEntryPath { .. } | ArchiveError::PathCollision { .. })
            if layout.change_names =>
        {
            build(names)
        }
        // An earlier entry with the path of a later one is not in this plan,
        // but the extraction gives it a name before the later one comes.
        Ok(plan) if in_order && has_passing_names(snapshot, &plan, layout) => {
            let named = build(names)?;
            Ok(if named.changed_names.is_empty() {
                plan
            } else {
                named
            })
        }
        result => result,
    }
}

/// Whether an extraction in the order of the entries gives names that are not
/// those of `plan`: to an entry that a later one replaces, to a hard link that
/// waits for a file that never comes, or to the item that a kept `._` file
/// describes, which may not be in the archive.
fn has_passing_names(
    snapshot: &ArchiveSnapshot,
    plan: &ExtractionPlan,
    layout: Layout<'_>,
) -> bool {
    plan.skipped.iter().any(|skipped| {
        matches!(
            skipped.reason,
            SkipReason::Superseded | SkipReason::LinkUnresolved
        )
    }) || (layout.apple_double == AppleDoubleChoice::Keep && snapshot.has_apple_double())
}

/// Which names a plan gives.
#[derive(Clone, Copy, Eq, PartialEq)]
enum PlanNames {
    /// Those of the archive, or an error.
    Archive,
    /// Those of the archive where they fit, and others for the rest.
    OwnFirst,
    /// Each in its turn, for a TAR that is written as it is read.
    InOrder,
}

/// What gives the names in a plan.
enum Names<'l> {
    Archive,
    OwnFirst(Namer<'l>),
    InOrder(InOrder),
}

fn build_plan(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    started: Instant,
    layout: Layout<'_>,
    plan_names: PlanNames,
) -> Result<ExtractionPlan, ArchiveError> {
    let change_names = plan_names != PlanNames::Archive;
    check_job(started, limits, cancel)?;
    snapshot.require(ArchiveCapability::Extract)?;
    if !layout.apple_double.is_available() {
        return Err(ArchiveError::Unsupported(
            "only macOS can apply AppleDouble members as metadata; keep them as ._ files or leave them out".into(),
        ));
    }
    let ids = selected_ids(snapshot, selection, limits, cancel, started)?;
    let mut unresolved = Vec::new();
    for &id in &ids {
        check_job(started, limits, cancel)?;
        if entry_by_id(snapshot, id)?.name.state != NameState::Resolved {
            unresolved.push(id);
        }
    }
    if !unresolved.is_empty() {
        return Err(ArchiveError::FilenameEncodingRequired(unresolved));
    }
    let mut plan = ExtractionPlan {
        snapshot_id: snapshot.id.clone(),
        metadata_revision: snapshot.metadata_revision.clone(),
        entries: Vec::new(),
        total_bytes: 0,
        #[cfg(target_os = "macos")]
        incomplete_byte_total: false,
        total_files: 0,
        output_paths: 0,
        skipped: Vec::new(),
        single_top_level: None,
        apple_double: Vec::new(),
        changed_names: Vec::new(),
        outputs: Vec::new(),
        rules: layout.rules,
        numbers: Numbers::default(),
    };
    let mut apple_double = Vec::new();
    let mut nodes = BTreeMap::<String, PathNode>::new();
    let mut plan_bytes = 0usize;
    let superseded = superseded(snapshot, &ids, limits, cancel, started)?;
    let mut names = match plan_names {
        PlanNames::Archive => Names::Archive,
        PlanNames::InOrder => Names::InOrder(InOrder::default()),
        PlanNames::OwnFirst => {
            let paths = ids
                .iter()
                .filter(|id| !superseded.contains_key(id))
                .filter_map(|&id| snapshot.entry(id))
                .filter(|entry| !(layout.flatten && entry.kind == EntryKind::Directory))
                .map(|entry| {
                    let path = entry_path(entry);
                    if layout.flatten {
                        split_path(path).1
                    } else {
                        path
                    }
                });
            Names::OwnFirst(Namer::new(
                layout.rules,
                paths,
                limits,
                &mut plan_bytes,
                || check_job(started, limits, cancel),
            )?)
        }
    };
    // A kept `._` file is named after the file that it describes.
    let described = |id| match snapshot.apple_double_member(id)?.named_association()? {
        AppleDoubleOf::Entry(of) => Some(of),
        AppleDoubleOf::Root => None,
    };
    let keep = layout.apple_double == AppleDoubleChoice::Keep;
    let companions = plan_names == PlanNames::OwnFirst && keep;
    let order = if plan_names == PlanNames::InOrder {
        naming_order(snapshot, ids, layout.apple_double)
    } else {
        let (later, first): (Vec<_>, Vec<_>) = ids
            .into_iter()
            .partition(|&id| companions && described(id).is_some());
        first.into_iter().chain(later).collect()
    };
    // Entries that got a name in their turn and have no output.
    let mut unwritten = HashSet::new();
    // The flat names of the entries so far.
    let mut flat = HashSet::new();
    #[cfg(target_os = "macos")]
    const CHECK_BATCH: usize = 256;
    #[cfg(target_os = "macos")]
    let selected_count = order.len();
    #[cfg(target_os = "macos")]
    let order = order.into_iter().enumerate().map(|(index, id)| {
        // Report only the entries already considered. The check at the
        // start of the loop honors a cancellation from the callback.
        if index != 0
            && index.is_multiple_of(CHECK_BATCH)
            && let Some(checked) = layout.checked
        {
            checked(index, false);
        }
        id
    });
    for id in order {
        check_job(started, limits, cancel)?;
        let entry = entry_by_id(snapshot, id)?;
        if entry.is_top_folder() {
            continue;
        }
        let archived = entry.name.display.trim_end_matches('/');
        let directory = entry.kind == EntryKind::Directory;
        let mut naming = Naming {
            rules: layout.rules,
            limits,
            plan_bytes: &mut plan_bytes,
            disk: None,
            leaves: None,
            check: &|| check_job(started, limits, cancel),
        };
        // Whether it is written as a file although its name is that of a `._`
        // file, which its name goes with.
        let companion = keep
            && entry.kind == EntryKind::File
            && entry.link.is_none()
            && apple_double_describes(archived).is_some();
        if let Names::InOrder(order) = &mut names {
            order::detach(order, &mut nodes, layout.rules, (archived, directory));
            if (superseded.contains_key(&id)
                || snapshot.session.extraction_skip(id) == Some(SkipReason::LinkUnresolved))
                && takes_a_name(snapshot, entry, layout.apple_double, limits)
            {
                let arrival = Arrival {
                    id,
                    path: archived,
                    directory,
                    companion,
                };
                order.place(&mut nodes, arrival, &mut naming)?;
                unwritten.insert(id);
            }
        }
        if let Some(&same_folder) = superseded.get(&id) {
            if !same_folder {
                plan.skipped.push(SkippedOutput {
                    entry_id: Some(id),
                    path: entry.name.display.clone(),
                    reason: SkipReason::Superseded,
                });
            }
            continue;
        }
        if let Some(reason) = snapshot.session.extraction_skip(id) {
            plan.skipped.push(SkippedOutput {
                entry_id: Some(id),
                path: entry.name.display.clone(),
                reason,
            });
            continue;
        }
        // macOS metadata is applied or left out, or kept as an ordinary
        // `._` file, which goes on below like any other file. Its name
        // passes the path policy like any other, except for the trailing
        // dot of `._.`, the name for a folder's own metadata, which is
        // never written. Keep writes a member whatever its bytes hold, so
        // a member it has not read is kept by its name. A damaged member that
        // is to be left out is left out by its name too: it is no loss.
        let refused = |error: ArchiveError| match error {
            ArchiveError::UnsafeEntryPath { .. } if change_names => Ok(SkippedOutput {
                entry_id: Some(id),
                path: entry.name.display.clone(),
                reason: SkipReason::UnsafePath,
            }),
            error => Err(error),
        };
        if let Some(of) = snapshot.apple_double(id).or_else(|| {
            snapshot
                .apple_double_member(id)
                .filter(|member| match layout.apple_double {
                    AppleDoubleChoice::Keep => {
                        member.content == AppleDoubleContent::NotRead
                            && !folder_metadata(&member.path)
                    }
                    AppleDoubleChoice::Skip => {
                        matches!(member.content, AppleDoubleContent::Unreadable { .. })
                    }
                    _ => false,
                })
                .and_then(|member| member.named_association())
        }) {
            if layout.apple_double != AppleDoubleChoice::Keep
                || folder_metadata(&entry.name.display)
            {
                match validated_apple_double_path(entry, limits, change_names) {
                    Ok(()) => apple_double.push((id, of)),
                    Err(error) => plan.skipped.push(refused(error)?),
                }
                continue;
            }
            apple_double.push((id, of));
        }
        // A streamed TAR has passed the data of that file when the link comes.
        let names_nothing = change_names
            && matches!(entry.link, Some(EntryLink::HardLink { source })
            if snapshot.entry(source).is_some_and(|file| {
                check_reach(source, entry_path(file), limits).is_err()
            }));
        let reason = if names_nothing {
            Some(SkipReason::LinkUnresolved)
        } else {
            output_kind(entry)
        };
        if let Some(reason) = reason {
            plan.skipped.push(SkippedOutput {
                entry_id: Some(id),
                path: entry.name.display.clone(),
                reason,
            });
            continue;
        }
        match snapshot.check_entry(EntryAccess::Extract, id) {
            Err(ArchiveError::PasswordRequired { .. }) if layout.defer_password => {}
            Err(_) if snapshot.session.unread_reason(id).is_some() => {
                plan.skipped.push(SkippedOutput {
                    entry_id: Some(id),
                    path: entry.name.display.clone(),
                    reason: SkipReason::NotRead,
                });
                continue;
            }
            result => result?,
        }
        let mut path = match output_path(entry, limits, layout.rules, change_names) {
            Ok(path) => path,
            Err(error) => {
                plan.skipped.push(refused(error)?);
                continue;
            }
        };
        if layout.flatten {
            if entry.kind == EntryKind::Directory {
                plan.skipped.push(SkippedOutput {
                    entry_id: Some(id),
                    path,
                    reason: SkipReason::Layout,
                });
                continue;
            }
            if let Some((_, name)) = path.rsplit_once('/') {
                path = name.to_owned();
            }
            let key = layout.rules.key(&path);
            // Without other names, one that Keep Both gave can be here too.
            let given = !change_names && nodes.contains_key(&key);
            if !flat.insert(key) || given {
                match layout.duplicates {
                    ConflictChoice::Skip => {
                        plan.skipped.push(SkippedOutput {
                            entry_id: Some(id),
                            path,
                            reason: SkipReason::Duplicate,
                        });
                        continue;
                    }
                    ConflictChoice::KeepBoth if !layout.change_names => {
                        let base = layout.rules.to_number(&path, false);
                        path = (2..=MAX_KEEP_BOTH)
                            .map(|number| keep_both_name(&base, number, false))
                            .find(|candidate| !nodes.contains_key(&layout.rules.key(candidate)))
                            .ok_or_else(|| {
                                ArchiveError::Unsupported(format!(
                                    "no free name to keep both copies of {path}"
                                ))
                            })?;
                    }
                    // The collision check below refuses the duplicate.
                    _ => {}
                }
            }
        }
        let mut again = false;
        match &mut names {
            Names::Archive => {}
            Names::OwnFirst(namer) => {
                let describes = companions.then(|| described(id)).flatten();
                path = namer.place(&path, directory, (id, describes), naming.plan_bytes)?;
                again = directory
                    && nodes
                        .get(&layout.rules.key(&path))
                        .is_some_and(|node| node.explicit);
            }
            Names::InOrder(order) => {
                let arrival = Arrival {
                    id,
                    path: &path,
                    directory,
                    companion,
                };
                let placed = order.place(&mut nodes, arrival, &mut naming)?;
                path = placed.path;
                again = placed.again;
            }
        }
        if again {
            plan.skipped.push(SkippedOutput {
                entry_id: Some(id),
                path,
                reason: SkipReason::Duplicate,
            });
            continue;
        }
        plan.total_bytes = plan
            .total_bytes
            .checked_add(entry.size)
            .ok_or_else(|| ArchiveError::LimitExceeded("total extraction size overflow".into()))?;
        if plan.total_bytes > limits.stream.max_total_bytes {
            return Err(ArchiveError::LimitExceeded(
                "total extraction output bytes".into(),
            ));
        }
        if plan_names != PlanNames::InOrder {
            add_output(
                &mut nodes,
                (&path, directory, id),
                layout.rules,
                limits,
                &mut plan_bytes,
                || check_job(started, limits, cancel),
            )?;
        }
        if entry.kind == EntryKind::File {
            plan.total_files += 1;
            #[cfg(target_os = "macos")]
            if entry.recorded_size().is_none() {
                plan.incomplete_byte_total = true;
            }
        }
        plan.entries.push(PlannedExtractionEntry {
            entry_id: id,
            path,
            kind: entry.kind,
            size: entry.size,
        });
    }
    #[cfg(target_os = "macos")]
    if selected_count >= CHECK_BATCH
        && let Some(checked) = layout.checked
    {
        checked(selected_count, true);
        check_job(started, limits, cancel)?;
    }
    match names {
        Names::Archive => {}
        Names::OwnFirst(namer) => {
            (plan.changed_names, plan.numbers) = namer.into_changed();
            if layout.flatten {
                // The names were given to the last part of each path.
                for name in &mut plan.changed_names {
                    if let Some(entry) = name.entry_id.and_then(|id| snapshot.entry(id)) {
                        entry_path(entry).clone_into(&mut name.path);
                    }
                }
            }
        }
        Names::InOrder(order) => {
            keep_written(&mut nodes, &unwritten);
            plan.changed_names = order.changed(nodes.values());
            plan.numbers = order.into_numbers();
        }
    }
    if change_names {
        plan.entries.sort_by_key(|entry| entry.entry_id);
    }
    if layout.skip_empty_folders && !layout.flatten {
        drop_empty_folders(&mut plan, &mut nodes, started, limits, cancel)?;
    }
    if layout.apple_double != AppleDoubleChoice::Keep {
        drop_metadata_folders(snapshot, &mut plan, &mut nodes, &apple_double)?;
    }
    plan.apple_double = apple_double_items(snapshot, &plan, apple_double, layout.apple_double)?;
    plan.output_paths = nodes.len() as u64;
    // A folder that was left out has no name.
    plan.changed_names
        .retain(|name| nodes.contains_key(&layout.rules.key(&name.written)));
    let new_names: HashSet<&str> = plan
        .changed_names
        .iter()
        .filter(|name| name.problem != NameProblem::SameFolder)
        .map(|name| &*name.written)
        .collect();
    plan.outputs = nodes
        .into_values()
        .map(|node| OutputNode {
            entry: node.explicit.then_some(node.owner),
            new_name: new_names.contains(&*node.spelling),
            path: node.spelling,
            directory: node.directory,
        })
        .collect();
    // Parents before children: compare paths component by component.
    plan.outputs
        .sort_by(|left, right| left.path.split('/').cmp(right.path.split('/')));
    let mut top = plan.outputs.iter().filter(|node| !node.path.contains('/'));
    if let (Some(only), None) = (top.next(), top.next()) {
        plan.single_top_level = Some(only.path.clone());
    }
    Ok(plan)
}

/// Why an entry that the plan would write is left out for its kind. Whatever
/// the format, one that is no file, folder or link stops none of the others.
fn output_kind(entry: &ArchiveEntry) -> Option<SkipReason> {
    // A link is extracted only when the provider says what it refers to;
    // its target is checked when it is created.
    let link =
        entry.kind == EntryKind::Symlink && matches!(entry.link, Some(EntryLink::Symbolic { .. }));
    if entry.kind == EntryKind::Special && is_device_or_fifo(entry) {
        return Some(SkipReason::SpecialFile);
    }
    let known = link
        || entry.kind == EntryKind::File
        || (entry.kind == EntryKind::Directory && entry.size == 0);
    (!known).then_some(SkipReason::UnknownType)
}

/// The output path of an entry the plan writes, within the size limit of
/// one entry and the path policy.
/// With `change_names` it is still the archive's path, which only has to
/// lead into the destination.
fn output_path(
    entry: &ArchiveEntry,
    limits: &ExtractionLimits,
    rules: NameRules,
    change_names: bool,
) -> Result<String, ArchiveError> {
    if entry.size > limits.stream.max_entry_bytes {
        return Err(ArchiveError::LimitExceeded(format!(
            "entry {} output bytes",
            entry.id
        )));
    }
    let path = entry_path(entry);
    if change_names {
        check_reach(entry.id, path, limits)?;
    } else {
        rules.check(entry.id, path, limits)?;
        check_not_a_stage(entry.id, path)?;
    }
    Ok(path.to_owned())
}

/// Add the output `path` of entry `id`, a folder when `directory`, and the
/// folders above it to `nodes`, by their keys in `rules`. Two spellings of
/// one key, a file where a folder is, and two entries for one explicit
/// path collide.
fn add_output<N: AsMut<PathNode> + From<PathNode>>(
    nodes: &mut BTreeMap<String, N>,
    (path, directory_entry, id): (&str, bool, EntryId),
    rules: NameRules,
    limits: &ExtractionLimits,
    plan_bytes: &mut usize,
    check: impl Fn() -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    charge_plan(plan_bytes, path.len(), limits)?;
    let components: Vec<_> = path.split('/').collect();
    let mut prefix = String::new();
    for (index, component) in components.iter().enumerate() {
        check()?;
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(component);
        let key = rules.key(&prefix);
        let last = index + 1 == components.len();
        let directory = !last || directory_entry;
        if let Some(node) = nodes.get_mut(&key) {
            let node = node.as_mut();
            if node.spelling != prefix || !node.directory || !directory || (last && node.explicit) {
                return Err(ArchiveError::PathCollision {
                    path: prefix,
                    entries: vec![node.owner, id],
                });
            }
            if last {
                node.explicit = true;
                node.owner = id;
            }
        } else {
            if nodes.len() >= limits.max_output_paths {
                return Err(ArchiveError::LimitExceeded("output path count".into()));
            }
            charge_plan(plan_bytes, prefix.len() + key.len(), limits)?;
            nodes.insert(
                key,
                N::from(PathNode {
                    spelling: prefix.clone(),
                    directory,
                    owner: id,
                    explicit: last,
                    archived: None,
                    merged_owner: false,
                }),
            );
        }
    }
    Ok(())
}

impl AsRef<PathNode> for PathNode {
    fn as_ref(&self) -> &PathNode {
        self
    }
}

impl AsMut<PathNode> for PathNode {
    fn as_mut(&mut self) -> &mut PathNode {
        self
    }
}

/// The entries in the order in which an extraction that reads a TAR once gives
/// them their names: that of the archive, but for the `._` members that it
/// holds back as metadata and then writes as files. One whose item never comes
/// is written at the end. One of several for an item is written when the
/// second comes.
fn naming_order(
    snapshot: &ArchiveSnapshot,
    ids: BTreeSet<EntryId>,
    choice: AppleDoubleChoice,
) -> Vec<EntryId> {
    if choice == AppleDoubleChoice::Keep || !snapshot.has_apple_double() {
        return ids.into_iter().collect();
    }
    let held_until = |id| {
        let member = snapshot.apple_double_member(id)?;
        if !matches!(member.content, AppleDoubleContent::Metadata { .. }) {
            return None;
        }
        match member.target {
            AppleDoubleTarget::Missing | AppleDoubleTarget::ImplicitFolder => Some(EntryId::MAX),
            AppleDoubleTarget::Ambiguous { members, .. } if members.first() == Some(&id) => {
                members.get(1).copied()
            }
            _ => None,
        }
    };
    let mut order: Vec<_> = ids
        .into_iter()
        .map(|id| match held_until(id) {
            Some(later) => (later, false, id),
            None => (id, true, id),
        })
        .collect();
    order.sort_unstable();
    order.into_iter().map(|(_, _, id)| id).collect()
}

/// Whether an extraction in the order of the entries gives a name to `entry`,
/// which is not written in the end. A replaced `._` file is taken for one that
/// had no name when it holds only metadata, although the extraction gives it
/// one when another `._` file for the same item came before it.
fn takes_a_name(
    snapshot: &ArchiveSnapshot,
    entry: &ArchiveEntry,
    choice: AppleDoubleChoice,
    limits: &ExtractionLimits,
) -> bool {
    let path = entry.name.display.trim_end_matches('/');
    let metadata = choice != AppleDoubleChoice::Keep
        && entry.kind == EntryKind::File
        && entry.link.is_none()
        && apple_double_describes(path).is_some()
        && !matches!(
            snapshot.apple_double_content(entry.id),
            AppleDoubleContent::NotAppleDouble
                | AppleDoubleContent::NotMetadata { .. }
                | AppleDoubleContent::TooLarge
        );
    let written = match snapshot.session.extraction_skip(entry.id) {
        Some(reason) => reason == SkipReason::LinkUnresolved,
        None => !metadata && output_kind(entry).is_none(),
    };
    written && check_reach(entry.id, path, limits).is_ok()
}

/// Leave only the outputs in `nodes` that are written: no name that was given
/// to an entry in `unwritten`, and no folder that has nothing in it and no
/// entry.
fn keep_written(nodes: &mut BTreeMap<String, PathNode>, unwritten: &HashSet<EntryId>) {
    if unwritten.is_empty() {
        return;
    }
    let written = |node: &PathNode| node.explicit && !unwritten.contains(&node.owner);
    let mut folders = HashSet::new();
    for node in nodes.values().filter(|node| written(node)) {
        for (end, _) in node.spelling.rmatch_indices('/') {
            if !folders.insert(node.spelling[..end].to_owned()) {
                break;
            }
        }
    }
    nodes.retain(|_, node| written(node) || folders.contains(&node.spelling));
}

/// Give each output whose name is not the archive's the next number where the
/// folder `destination` has something with that name. That is no earlier copy
/// of the output, so it is not replaced, and a folder is not written into.
/// The same goes for an output whose own name the disk has for an item with
/// another name. Only the choice Skip leaves the name, and the output out,
/// also when it is for the path with the number, which a dry run shows. The
/// result has these paths, each with the one before the number.
fn number_past_existing(
    plan: &mut ExtractionPlan,
    snapshot: &ArchiveSnapshot,
    destination: &Path,
    (options, promised): (&ExtractionOptions, bool),
    check: impl Fn() -> Result<(), ArchiveError>,
) -> Result<Vec<(String, String)>, ArchiveError> {
    let can_be_second = |node: &OutputNode| disk_names::can_be_second(split_path(&node.path).1);
    if !(plan.outputs.iter()).any(|node| node.new_name || can_be_second(node)) {
        return Ok(Vec::new());
    }
    // What cannot be opened is refused where the extraction opens it.
    let Ok(root) = Dir::open_ambient_dir(destination, ambient_authority()) else {
        return Ok(Vec::new());
    };
    let rules = plan.rules;
    let mut disk = DiskNames::default();
    let mut taken: HashSet<String> = plan
        .outputs
        .iter()
        .map(|node| rules.key(&node.path))
        .collect();
    let mut left_out = Vec::new();
    // The folders whose contents go into one that may exist.
    let mut merged = HashSet::from([""]);
    let mut opened: Option<(&str, Option<Dir>)> = None;
    let mut moved = HashMap::new();
    for node in &plan.outputs {
        check()?;
        let (parent, name) = split_path(&node.path);
        if !merged.contains(parent) {
            continue;
        }
        let choice = options.choice(&node.path, node.directory);
        if !node.new_name && node.directory && choice == ConflictChoice::Merge {
            merged.insert(&node.path);
        }
        // The system chose the name of a promised item.
        let chosen = promised && parent.is_empty();
        if choice == ConflictChoice::Skip || !(node.new_name || (can_be_second(node) && !chosen)) {
            continue;
        }
        if opened.as_ref().is_none_or(|(path, _)| *path != parent) {
            opened = Some((parent, open_path(&root, parent).ok()));
        }
        let Some((_, Some(folder))) = &opened else {
            continue;
        };
        if !matches!(probe(folder, name), Ok(Some(_)))
            || !(node.new_name || disk.is_another(folder, parent, name))
        {
            continue;
        }
        merged.remove(&*node.path);
        if options.names == NameChoice::Stop {
            // Keep Both leaves the other item too.
            if choice == ConflictChoice::KeepBoth {
                continue;
            }
            return Err(ArchiveError::UnsafeEntryPath {
                entry_id: first_entry(plan, node),
                reason: format!(
                    "the destination has another item that it also finds by the name {}",
                    Quoted(name)
                ),
            });
        }
        let path = plan
            .numbers
            .next(rules, (&node.path, parent), node.directory, |path| {
                check()?;
                Ok(!taken.contains(&rules.key(path))
                    && probe(folder, split_path(path).1)?.is_none())
            })?;
        if options.choices.get(&path) == Some(&ConflictChoice::Skip) {
            left_out.push((path, node.path.clone()));
            continue;
        }
        taken.insert(rules.key(&path));
        moved.insert(node.path.clone(), path);
    }
    if moved.is_empty() {
        return Ok(left_out);
    }
    for node in &mut plan.outputs {
        if !node.new_name && moved.contains_key(&node.path) {
            node.new_name = true;
            plan.changed_names.push(ChangedName {
                entry_id: node.entry,
                path: match node.entry {
                    Some(id) => entry_path(entry_by_id(snapshot, id)?).to_owned(),
                    None => node.path.clone(),
                },
                written: node.path.clone(),
                directory: node.directory,
                problem: NameProblem::Taken,
            });
        }
    }
    let renamed: HashMap<&str, &str> = moved
        .iter()
        .map(|(path, written)| (&**path, &**written))
        .collect();
    let update = |path: &mut String| *path = written_path(path, &renamed);
    plan.entries
        .iter_mut()
        .for_each(|item| update(&mut item.path));
    plan.outputs
        .iter_mut()
        .for_each(|node| update(&mut node.path));
    plan.changed_names
        .iter_mut()
        .for_each(|name| update(&mut name.written));
    plan.single_top_level.iter_mut().for_each(update);
    for item in &mut plan.apple_double {
        if planned_item(item) {
            update(&mut item.describes);
        }
        if let AppleDoubleAction::Keep { written } = &mut item.action {
            update(written);
        }
    }
    plan.outputs
        .sort_by(|left, right| left.path.split('/').cmp(right.path.split('/')));
    Ok(left_out)
}

/// The entry of the output `node`, or the first one in a folder that has none.
fn first_entry(plan: &ExtractionPlan, node: &OutputNode) -> EntryId {
    let inside = |entry: &&PlannedExtractionEntry| {
        let rest = entry.path.strip_prefix(&*node.path);
        rest.is_some_and(|rest| rest.starts_with('/'))
    };
    node.entry
        .or_else(|| Some(plan.entries.iter().find(inside)?.entry_id))
        .unwrap_or_default()
}

/// Give the outputs of `plan` the names that they get beside what the
/// destination has, and check the choices for single paths. A choice can name
/// a path as the archive gives it or with the number that it gets here. The
/// result is `options` with the choices for the paths before the numbers.
fn settle_names<'o>(
    plan: &mut ExtractionPlan,
    snapshot: &ArchiveSnapshot,
    destination: &Path,
    (options, promised): (&'o ExtractionOptions, bool),
    check: impl Fn() -> Result<(), ArchiveError>,
) -> Result<Cow<'o, ExtractionOptions>, ArchiveError> {
    #[cfg(target_os = "macos")]
    if options.require_layout_output
        && plan.outputs.is_empty()
        && !plan.skipped.is_empty()
        && plan
            .skipped
            .iter()
            .all(|skip| skip.reason == SkipReason::Layout)
    {
        return Err(ArchiveError::Unsupported(
            "the layout leaves out every selected folder. Keep empty folders to extract them"
                .into(),
        ));
    }
    let mut settled = Cow::Borrowed(options);
    let mut unknown = unknown_choices(plan, options.choices.iter().collect())?;
    if options.placement == Placement::ExistingDirectory {
        let left_out =
            number_past_existing(plan, snapshot, destination, (options, promised), check)?;
        for (numbered, path) in left_out {
            unknown.retain(|(choice, _)| **choice != numbered);
            settled.to_mut().choices.insert(path, ConflictChoice::Skip);
        }
        unknown = unknown_choices(plan, unknown)?;
    }
    match unknown.first() {
        None => Ok(settled),
        Some((path, _)) => Err(ArchiveError::Unsupported(format!(
            "{path} is not an output of this extraction"
        ))),
    }
}

/// Whether `item` describes an output of the plan, by its path there.
fn planned_item(item: &AppleDoubleItem) -> bool {
    !matches!(
        item.action,
        AppleDoubleAction::Skip {
            reason: AppleDoubleSkip::NotExtracted
        }
    )
}

/// Where the output `planned` is, when `renamed` has the paths that got
/// another name, each below the folder that it was written into.
fn written_path(planned: &str, renamed: &HashMap<&str, &str>) -> String {
    let mut written = String::new();
    for name in planned.split('/') {
        written = join(&written, name);
        if let Some(&other) = renamed.get(&*written) {
            other.clone_into(&mut written);
        }
    }
    written
}

/// Leave out the folders, explicit or implicit, that hold no planned file.
fn drop_empty_folders(
    plan: &mut ExtractionPlan,
    nodes: &mut BTreeMap<String, PathNode>,
    started: Instant,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    let files: BTreeSet<&str> = nodes
        .values()
        .filter(|node| !node.directory)
        .map(|node| node.spelling.as_str())
        .collect();
    let mut empty = BTreeSet::new();
    for (key, node) in nodes.iter() {
        check_job(started, limits, cancel)?;
        if !node.directory {
            continue;
        }
        let prefix = format!("{}/", node.spelling);
        let holds_a_file = files
            .range(prefix.as_str()..)
            .next()
            .is_some_and(|file| file.starts_with(&prefix));
        if !holds_a_file {
            empty.insert((key.clone(), node.spelling.clone()));
        }
    }
    let empty_paths: HashSet<&str> = empty.iter().map(|(_, path)| path.as_str()).collect();
    plan.entries.retain(|entry| {
        let keep =
            !(entry.kind == EntryKind::Directory && empty_paths.contains(entry.path.as_str()));
        if !keep {
            plan.skipped.push(SkippedOutput {
                entry_id: Some(entry.entry_id),
                path: entry.path.clone(),
                reason: SkipReason::Layout,
            });
        }
        keep
    });
    for (key, _) in &empty {
        nodes.remove(key);
    }
    Ok(())
}

/// Leave out the folders under `__MACOSX` that held only AppleDouble
/// members, which are applied or left out rather than written: Finder's
/// Compress puts them there, mirroring the archive's folders. A folder that
/// holds anything written, or held no member, is written as usual.
fn drop_metadata_folders(
    snapshot: &ArchiveSnapshot,
    plan: &mut ExtractionPlan,
    nodes: &mut BTreeMap<String, PathNode>,
    members: &[(EntryId, AppleDoubleOf)],
) -> Result<(), ArchiveError> {
    let sequestered = |path: &str| {
        path == SEQUESTERED_FOLDER
            || path
                .strip_prefix(SEQUESTERED_FOLDER)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    let mut held = BTreeSet::new();
    for (id, _) in members {
        let path = &entry_by_id(snapshot, *id)?.name.display;
        if sequestered(path) {
            held.insert(path.clone());
        }
    }
    if held.is_empty() {
        return Ok(());
    }
    let written: BTreeSet<String> = plan
        .entries
        .iter()
        .filter(|entry| entry.kind != EntryKind::Directory && sequestered(&entry.path))
        .map(|entry| entry.path.clone())
        .collect();
    let under = |set: &BTreeSet<String>, folder: &str| {
        let prefix = format!("{folder}/");
        set.range(prefix.clone()..)
            .next()
            .is_some_and(|path| path.starts_with(&prefix))
    };
    let mut dropped = Vec::new();
    plan.entries.retain(|entry| {
        let archived = snapshot.entry(entry.entry_id).map(entry_path);
        let drop = entry.kind == EntryKind::Directory
            && sequestered(&entry.path)
            && archived.is_some_and(|path| under(&held, path))
            && !under(&written, &entry.path);
        if drop {
            dropped.push(SkippedOutput {
                entry_id: Some(entry.entry_id),
                path: entry.path.clone(),
                reason: SkipReason::MacMetadataFolder,
            });
        }
        !drop
    });
    if dropped.is_empty() {
        return Ok(());
    }
    plan.skipped.extend(dropped);
    // Keep the folders that still have something of the plan in or under
    // them, explicit or implicit.
    let remaining: BTreeSet<String> = plan
        .entries
        .iter()
        .filter(|entry| sequestered(&entry.path))
        .map(|entry| entry.path.clone())
        .collect();
    nodes.retain(|_, node| {
        !sequestered(&node.spelling)
            || remaining.contains(&node.spelling)
            || under(&remaining, &node.spelling)
    });
    Ok(())
}

/// The selection an extraction works on, after reading the `._` members it
/// involves: those selected and, when `layout` applies metadata, those that
/// describe a selected file or folder. Each member read is checked to hold
/// only AppleDouble metadata. With Apply, a verified member of a selected
/// item is added, even when its row was not selected, such as a folder's
/// member beside the folder or under `__MACOSX`. Selecting a member alone
/// never adds the item it describes. Keep and Leave Out keep the selection.
///
/// Keep writes each member with its exact bytes whatever they hold, so it
/// reads only `._.`, a name no file may have: metadata there is left out,
/// and anything else is refused by the path policy, as it always was.
///
/// The members are read in one pass, reported to `progress` as
/// [`ExtractionPhase::ReadingMetadata`]. With Apply, a member of a
/// selected item that cannot be read leaves the item without its metadata;
/// the warnings returned with the selection name each one. For an
/// extraction into `target` the pass keeps the files it decodes on the way
/// to the members of a solid archive, and its stream, as [`spool`] says.
#[allow(clippy::too_many_arguments)]
fn apple_double_selection<'s>(
    snapshot: &'s ArchiveSnapshot,
    selection: &ExtractionSelection,
    layout: Layout<'_>,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    started: Instant,
    progress: &mut dyn FnMut(ExtractionProgress),
    target: Option<spool::Target<'_>>,
) -> Result<Selected<'s>, ArchiveError> {
    let choice = layout.apple_double;
    read_involved_members(
        snapshot, selection, layout, limits, cancel, started, progress, target,
    )
    .map(|read| read.select(snapshot, selection, choice))
}

/// The members an extraction involves, once they are read: the first half
/// of [`apple_double_selection`]. What Apply or Leave Out reads is enough
/// for Keep as well.
#[allow(clippy::too_many_arguments)]
fn read_involved_members<'s>(
    snapshot: &'s ArchiveSnapshot,
    selection: &ExtractionSelection,
    layout: Layout<'_>,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    started: Instant,
    progress: &mut dyn FnMut(ExtractionProgress),
    target: Option<spool::Target<'_>>,
) -> Result<InvolvedMembers<'s>, ArchiveError> {
    if !snapshot.has_apple_double() {
        return Ok(InvolvedMembers::default());
    }
    check_job(started, limits, cancel)?;
    let ids = selected_ids(snapshot, selection, limits, cancel, started)?;
    let apply = layout.apple_double == AppleDoubleChoice::Apply;
    let keep = layout.apple_double == AppleDoubleChoice::Keep;
    let mut members = BTreeSet::new();
    for &id in &ids {
        check_job(started, limits, cancel)?;
        if snapshot
            .apple_double_member(id)
            .is_some_and(|member| !keep || folder_metadata(&member.path))
        {
            members.insert(id);
        }
        if apply {
            members.extend(snapshot.apple_double_describing(id).iter().copied());
        }
    }
    let mut stream_limits = limits.stream.clone();
    stream_limits.operation_timeout = stream_limits
        .operation_timeout
        .saturating_sub(started.elapsed());
    let unread = unread_members(snapshot, members.iter().copied());
    let mut spool = None;
    if !unread.is_empty() {
        let mut report = |read: MembersRead| {
            progress(ExtractionProgress {
                phase: ExtractionPhase::ReadingMetadata,
                completed_entries: read.done,
                total_entries: read.total,
                bytes_written: read.bytes,
                total_bytes: 0,
                current_entry: read.current,
            });
        };
        // Keep makes no members of the plan that the pass would read, and
        // reads only those of folders.
        if let Some(target) = target.filter(|_| !keep) {
            let wanted: BTreeSet<EntryId> = ids.iter().chain(&members).copied().collect();
            spool = spool::read(
                snapshot,
                &wanted,
                &unread,
                target,
                &stream_limits,
                cancel,
                &mut report,
            )?;
        }
        if spool.is_none() {
            read_members(snapshot, &unread, &stream_limits, cancel, &mut report)?;
        }
        progress(checking());
    }
    Ok(InvolvedMembers {
        ids,
        members,
        spool,
    })
}

/// What [`read_involved_members`] read, from which the selection for a
/// choice is made.
#[derive(Default)]
struct InvolvedMembers<'s> {
    /// The selected entries.
    ids: BTreeSet<EntryId>,
    members: BTreeSet<EntryId>,
    /// See [`Selected::spool`].
    spool: Option<spool::Spool<'s>>,
}

impl<'s> InvolvedMembers<'s> {
    /// How many of the selected entries are the metadata of an item, which
    /// the choice decides about. Any other `._` file is an ordinary file
    /// under every choice.
    fn metadata_selected(&self, snapshot: &ArchiveSnapshot) -> u64 {
        self.ids
            .iter()
            .filter(|&&id| snapshot.apple_double(id).is_some())
            .count() as u64
    }

    fn select(
        self,
        snapshot: &ArchiveSnapshot,
        selection: &ExtractionSelection,
        choice: AppleDoubleChoice,
    ) -> Selected<'s> {
        let Self {
            mut ids,
            members,
            spool,
        } = self;
        if choice != AppleDoubleChoice::Apply || *selection == ExtractionSelection::All {
            return Selected {
                selection: selection.clone(),
                warnings: Vec::new(),
                spool,
            };
        }
        // A selected item whose metadata cannot be read is extracted without
        // it, as with Leave Out, and the review and the report say so. A
        // member the user selected goes on as an ordinary file, as any other.
        let mut warnings = Vec::new();
        for &id in &members {
            if !ids.contains(&id)
                && let Some(member) = snapshot.apple_double_member(id)
                && let AppleDoubleContent::Unreadable { reason } = &member.content
            {
                warnings.push(format!(
                    "The macOS metadata of {:?} in {:?} is not applied: {reason}.",
                    member.describes, member.path
                ));
            }
        }
        let mut added = false;
        for id in members {
            if !ids.contains(&id)
                && let Some(AppleDoubleOf::Entry(item)) = snapshot.apple_double(id)
                && ids.contains(&item)
            {
                ids.insert(id);
                added = true;
            }
        }
        let selection = if added {
            ExtractionSelection::ExactEntries(ids.into_iter().collect())
        } else {
            selection.clone()
        };
        Selected {
            selection,
            warnings,
            spool,
        }
    }
}

/// The selection an extraction works on, from [`apple_double_selection`].
struct Selected<'s> {
    selection: ExtractionSelection,
    /// Warnings about members of selected items that could not be read.
    warnings: Vec<String>,
    /// The pass over the members, when it kept its work.
    spool: Option<spool::Spool<'s>>,
}

fn charge_plan(
    bytes: &mut usize,
    added: usize,
    limits: &ExtractionLimits,
) -> Result<(), ArchiveError> {
    *bytes = bytes
        .checked_add(added)
        .ok_or_else(|| ArchiveError::LimitExceeded("extraction plan size".into()))?;
    if *bytes > limits.max_plan_bytes {
        return Err(ArchiveError::LimitExceeded("extraction plan bytes".into()));
    }
    Ok(())
}

/// The path of `entry` in the archive, without a folder's last slash.
fn entry_path(entry: &ArchiveEntry) -> &str {
    let name = &entry.name.display;
    if entry.kind == EntryKind::Directory {
        name.strip_suffix('/').unwrap_or(name)
    } else {
        name
    }
}

/// Check an AppleDouble member's path against the path policy. `._.` is the
/// name for a folder's own metadata and is never written, so only the
/// folder above it is checked; every other member's whole path is.
/// With `change_names` it only has to stay inside the destination.
fn validated_apple_double_path(
    entry: &ArchiveEntry,
    limits: &ExtractionLimits,
    change_names: bool,
) -> Result<(), ArchiveError> {
    let path = match entry.name.display.as_str() {
        "._." => return Ok(()),
        path => path.strip_suffix("/._.").unwrap_or(path),
    };
    if change_names {
        return check_reach(entry.id, path, limits);
    }
    NameRules::default().check(entry.id, path, limits)?;
    check_not_a_stage(entry.id, path)
}

/// Whether `path` names a folder's own AppleDouble member, `._.`, a name
/// that is never written.
fn folder_metadata(path: &str) -> bool {
    path == "._." || path.ends_with("/._.")
}

/// What extraction does with the selected AppleDouble members, as `choice`
/// says: apply each to the planned file or folder it describes, keep it as
/// the planned `._` file, or leave it out.
fn apple_double_items(
    snapshot: &ArchiveSnapshot,
    plan: &ExtractionPlan,
    members: Vec<(EntryId, AppleDoubleOf)>,
    choice: AppleDoubleChoice,
) -> Result<Vec<AppleDoubleItem>, ArchiveError> {
    if members.is_empty() {
        return Ok(Vec::new());
    }
    let planned: HashMap<EntryId, &PlannedExtractionEntry> = plan
        .entries
        .iter()
        .map(|entry| (entry.entry_id, entry))
        .collect();
    let skip = |reason| AppleDoubleAction::Skip { reason };
    members
        .into_iter()
        .map(|(id, of)| {
            let path = entry_by_id(snapshot, id)?.name.display.clone();
            let (describes, applies) = match of {
                AppleDoubleOf::Root => (String::new(), Ok(())),
                AppleDoubleOf::Entry(partner) => match planned.get(&partner) {
                    Some(item) => {
                        let plain = item.kind == EntryKind::Directory
                            || (item.kind == EntryKind::File
                                && entry_by_id(snapshot, partner)?.link.is_none());
                        let applies = if plain {
                            Ok(())
                        } else {
                            Err(AppleDoubleSkip::NotAFileOrFolder)
                        };
                        (item.path.clone(), applies)
                    }
                    None => (
                        entry_by_id(snapshot, partner)?
                            .name
                            .display
                            .trim_end_matches('/')
                            .to_owned(),
                        Err(AppleDoubleSkip::NotExtracted),
                    ),
                },
            };
            let action = match choice {
                AppleDoubleChoice::Apply => {
                    applies.map_or_else(skip, |()| AppleDoubleAction::Apply)
                }
                AppleDoubleChoice::Skip => skip(AppleDoubleSkip::LeftOut),
                AppleDoubleChoice::Keep if folder_metadata(&path) => {
                    skip(AppleDoubleSkip::TrailingDot)
                }
                // A flat extraction may leave a second file of the same
                // name out.
                AppleDoubleChoice::Keep => match planned.get(&id) {
                    Some(item) => AppleDoubleAction::Keep {
                        written: item.path.clone(),
                    },
                    None => skip(AppleDoubleSkip::FileNotWritten),
                },
            };
            Ok(AppleDoubleItem {
                entry_id: id,
                path,
                describes,
                action,
            })
        })
        .collect()
}

/// Whether the archive records the entry as a character or block device, a
/// FIFO or a socket, from the file type bits of its POSIX mode.
fn is_device_or_fifo(entry: &ArchiveEntry) -> bool {
    matches!(
        entry.unix_mode.map(|mode| mode & 0o170_000),
        Some(0o010_000 | 0o020_000 | 0o060_000 | 0o140_000)
    )
}

/// Compare archive output names across filesystems that fold case or normalize Unicode.
pub fn portable_collision_key(path: &str) -> String {
    // Decomposition leaves ASCII unchanged, and default folding only
    // lowercases its uppercase letters.
    if path.is_ascii() {
        return path.to_ascii_lowercase();
    }
    path.nfd().default_case_fold().nfd().collect()
}

/// Check a path against the names that this system can hold.
pub(super) fn validate_local_path(
    entry_id: EntryId,
    path: &str,
    limits: &ExtractionLimits,
) -> Result<(), ArchiveError> {
    NameRules::default().check(entry_id, path, limits)
}

/// Check the path of something that only goes into an archive, which can hold
/// names that this system cannot. A name that the user types has a check of
/// its own.
pub(super) fn validate_archive_path(
    entry_id: EntryId,
    path: &str,
    limits: &ExtractionLimits,
) -> Result<(), ArchiveError> {
    NameRules::IN_ARCHIVE.check(entry_id, path, limits)
}

/// Check a path against the names that an archive folder shows on macOS and
/// Linux. They can hold names that Windows cannot, such as `What's new?.txt`.
///
/// A path that leaves the destination is refused, and so is one that starts
/// at the root of a drive. `._.` is refused too: macOS keeps a folder's own
/// metadata there.
pub(super) fn validate_unix_path(
    entry_id: EntryId,
    path: &str,
    limits: &ExtractionLimits,
) -> Result<(), ArchiveError> {
    let Err(refused) = validate_portable_path(entry_id, path, limits) else {
        return Ok(());
    };
    let held = |component: &str| {
        !matches!(component, "" | "." | ".." | "._.") && native_length(component) <= 255
    };
    let drive = matches!(path.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', b'/', ..]);
    if !drive
        && path.len() <= limits.max_path_bytes
        && !path.contains('\0')
        && path.split('/').count() <= limits.max_path_depth
        && path.split('/').all(held)
    {
        return Ok(());
    }
    Err(refused)
}

/// Check a path against the names that every supported system can hold.
/// Names typed in ArcForge follow it.
pub(super) fn validate_portable_path(
    entry_id: EntryId,
    path: &str,
    limits: &ExtractionLimits,
) -> Result<(), ArchiveError> {
    let fail = |reason: &str| ArchiveError::UnsafeEntryPath {
        entry_id,
        reason: reason.into(),
    };
    if path.is_empty() || path.len() > limits.max_path_bytes {
        return Err(fail(
            "empty path or path exceeds the extraction length limit",
        ));
    }
    if path.starts_with('/') || path.contains('\\') {
        return Err(fail(
            "absolute paths and backslashes are not portable relative archive paths",
        ));
    }
    if path
        .chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
    {
        return Err(fail(
            "control characters, drive/stream syntax or reserved filename characters",
        ));
    }
    for (depth, component) in path.split('/').enumerate() {
        if depth >= limits.max_path_depth {
            return Err(fail("path nesting exceeds the extraction limit"));
        }
        if component.is_empty() || matches!(component, "." | "..") {
            return Err(fail(
                "empty, current-directory or parent-directory path component",
            ));
        }
        if component.len() > 255 || component.ends_with(['.', ' ']) {
            return Err(fail("overlong component or trailing dot/space alias"));
        }
        if reserved_device_name(component) {
            return Err(fail("reserved device name"));
        }
    }
    Ok(())
}

/// Whether `name` is one ArcForge keeps for its extraction stages: a stage
/// folder's, or a Windows replacement's with `.part`. A later extraction
/// removes a folder with such a name that looks like a stage a crash left,
/// so no file ArcForge writes takes one.
pub(in crate::archive) fn reserved_stage_name(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(stage::reserved_name)
}

pub(in crate::archive) fn reserved_device_name(component: &str) -> bool {
    let base = component
        .split('.')
        .next()
        .unwrap_or(component)
        .trim_end()
        .to_uppercase();
    matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        base.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}

/// One file or directory offered to a native drag destination. The entries
/// of a directory are expanded by the caller against the view it dragged.
pub struct PromisedExtraction<'a> {
    pub archive_path: &'a str,
    pub directory: bool,
    pub entries: &'a [EntryId],
    pub destination: &'a Path,
}

struct PromisedRoot<'a> {
    archive_path: &'a str,
    directory: bool,
    name: &'a str,
    #[cfg(target_os = "macos")]
    replacement: Option<promise_replace::ReviewedFile>,
}

/// Extract one accepted native file promise. The recipient names the new
/// file or directory. Keep the rest of the selected directory's hierarchy
/// and use the extraction engine's preflight, cancellation and reporting.
pub fn extract_promised(
    snapshot: &ArchiveSnapshot,
    promise: PromisedExtraction<'_>,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<ExtractionReport, ArchiveError> {
    let name = promise_filename(promise.destination)?;
    let parent = promise
        .destination
        .parent()
        .ok_or(ArchiveError::DestinationChanged)?;
    let existing = ExistingRoot::open(parent)?;
    let root = PromisedRoot {
        archive_path: promise.archive_path,
        directory: promise.directory,
        name,
        #[cfg(target_os = "macos")]
        replacement: None,
    };
    extract_promised_in(
        snapshot,
        promise,
        (existing, root),
        limits,
        cancel,
        progress,
    )
}

/// Publish one regular entry over the exact existing file the user
/// reviewed. The destination supplied to the promise must match that review.
#[cfg(target_os = "macos")]
pub fn extract_reviewed_promise(
    snapshot: &ArchiveSnapshot,
    promise: PromisedExtraction<'_>,
    reviewed: ReviewedPromiseReplacement,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<ExtractionReport, ArchiveError> {
    let name = promise_filename(promise.destination)?;
    if promise.directory
        || !matches!(promise.entries, [entry]
        if snapshot.entry(*entry).is_some_and(|entry| entry.kind == EntryKind::File && entry.link.is_none()))
    {
        return Err(ArchiveError::InvalidDestination(
            "a reviewed promise replaces one regular file".into(),
        ));
    }
    let ReviewedPromiseReplacement {
        root: existing,
        file,
    } = reviewed;
    if promise.destination.parent() != Some(&existing.path) {
        return Err(ArchiveError::DestinationChanged);
    }
    existing.verify()?;
    file.verify(&existing.dir, name)?;
    let root = PromisedRoot {
        archive_path: promise.archive_path,
        directory: false,
        name,
        replacement: Some(file),
    };
    extract_promised_in(
        snapshot,
        promise,
        (existing, root),
        limits,
        cancel,
        progress,
    )
}

fn promise_filename(destination: &Path) -> Result<&str, ArchiveError> {
    let invalid =
        || ArchiveError::InvalidDestination("the drag destination needs a new filename".into());
    let name = destination
        .file_name()
        .and_then(|leaf| leaf.to_str())
        .ok_or_else(invalid)?;
    let final_component = destination
        .as_os_str()
        .as_encoded_bytes()
        .rsplit(|&byte| byte == b'/' || (cfg!(windows) && byte == b'\\'))
        .next();
    if !destination.is_absolute()
        || final_component != Some(name.as_bytes())
        || stage::reserved_name(name)
    {
        return Err(invalid());
    }
    Ok(name)
}

fn extract_promised_in(
    snapshot: &ArchiveSnapshot,
    promise: PromisedExtraction<'_>,
    (existing, root): (ExistingRoot, PromisedRoot<'_>),
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<ExtractionReport, ArchiveError> {
    let files = ConflictChoice::Stop;
    #[cfg(target_os = "macos")]
    let files = if root.replacement.is_some() {
        ConflictChoice::Replace
    } else {
        files
    };
    let options = ExtractionOptions {
        placement: Placement::ExistingDirectory,
        preserve_metadata: true,
        files,
        folders: ConflictChoice::Stop,
        ..ExtractionOptions::default()
    };
    let parent = promise
        .destination
        .parent()
        .ok_or(ArchiveError::DestinationChanged)?;
    let started = Instant::now();
    progress(checking());
    check_options(&options)?;
    let selection = ExtractionSelection::ExactEntries(promise.entries.to_vec());
    let below = Below::of(snapshot, &selection, options.names);
    let snapshot = &*below.snapshot;
    let archive_path = below_destination(root.archive_path, root.directory);
    let root = PromisedRoot {
        archive_path: archive_path.as_deref().unwrap_or(root.archive_path),
        ..root
    };
    let Selected {
        selection,
        warnings,
        spool,
    } = apple_double_selection(
        snapshot,
        &selection,
        Layout::from(&options),
        limits,
        cancel,
        started,
        &mut *progress,
        None,
    )?;
    extract_selected(
        snapshot,
        &selection,
        (parent, Some((root, existing))),
        &options,
        (limits, cancel, started),
        progress,
        warnings,
        spool,
        #[cfg(test)]
        None,
    )
    .map(|report| below.counted(report))
}

fn promise_paths(
    snapshot: &ArchiveSnapshot,
    plan: &mut ExtractionPlan,
    root: &PromisedRoot<'_>,
    (limits, cancel, started): (&ExtractionLimits, &CancellationToken, Instant),
) -> Result<(), ArchiveError> {
    let outside = || {
        ArchiveError::Unsupported(
            "the selected entries do not fit in the promised file or directory".into(),
        )
    };
    // Each name of a path in the archive has one name in the plan, so the
    // promised item is as deep in both. Its own name is the recipient's.
    let depth = root.archive_path.split('/').count();
    let inside = |entry: &ArchiveEntry| {
        entry
            .name
            .display
            .strip_prefix(root.archive_path)
            .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('/'))
    };
    let planned = plan
        .entries
        .iter()
        .find(|planned| snapshot.entry(planned.entry_id).is_some_and(inside))
        .and_then(|planned| {
            let ends = planned.path.match_indices('/').map(|(end, _)| end);
            let end = ends.chain([planned.path.len()]).nth(depth - 1)?;
            Some(planned.path[..end].to_owned())
        })
        .ok_or_else(outside)?;
    let rebased = |path: &str| {
        path.strip_prefix(&*planned)
            .filter(|suffix| suffix.is_empty() || suffix.starts_with('/'))
            .map(|suffix| format!("{}{suffix}", root.name))
    };
    let mut plan_bytes = 0;
    if !plan
        .outputs
        .iter()
        .any(|node| node.path == planned && node.directory == root.directory)
    {
        return Err(outside());
    }
    if let Some(skipped) = plan
        .skipped
        .iter()
        // A second record of a folder that is written leaves nothing out.
        .find(|item| {
            !matches!(
                item.reason,
                SkipReason::MacMetadataFolder | SkipReason::Duplicate
            )
        })
    {
        return Err(ArchiveError::Unsupported(format!(
            "the promised selection includes an entry that cannot be extracted: {:?}",
            skipped.path
        )));
    }
    for entry in &mut plan.entries {
        check_job(started, limits, cancel)?;
        if entry.kind == EntryKind::Symlink {
            return Err(ArchiveError::Unsupported(
                "use Extract for symbolic links so their target paths keep the archive layout"
                    .into(),
            ));
        }
        let path = rebased(&entry.path).ok_or_else(outside)?;
        plan.rules.check(entry.entry_id, &path, limits)?;
        charge_plan(&mut plan_bytes, path.len(), limits)?;
        entry.path = path;
    }
    for item in &mut plan.apple_double {
        check_job(started, limits, cancel)?;
        if item.action == AppleDoubleAction::Apply {
            if item.describes.is_empty() {
                item.action = AppleDoubleAction::Skip {
                    reason: AppleDoubleSkip::NotExtracted,
                };
            } else {
                item.describes = rebased(&item.describes).ok_or_else(outside)?;
            }
        }
        if let AppleDoubleAction::Keep { written } = &mut item.action {
            *written = rebased(written).ok_or_else(outside)?;
        }
    }
    plan.outputs.retain_mut(|node| {
        if let Some(path) = rebased(&node.path) {
            node.new_name &= node.path != planned;
            node.path = path;
            true
        } else {
            // The entries were checked above. The only other nodes are
            // implicit parents of the selected root, which Finder omits.
            false
        }
    });
    for node in &plan.outputs {
        check_job(started, limits, cancel)?;
        charge_plan(
            &mut plan_bytes,
            node.path.len() + portable_collision_key(&node.path).len(),
            limits,
        )?;
    }
    plan.changed_names.retain_mut(|name| {
        let inside = rebased(&name.written).filter(|_| name.written != planned);
        inside.map(|path| name.written = path).is_some()
    });
    // The numbers were counted by the paths before.
    plan.numbers = Numbers::default();
    plan.output_paths = plan.outputs.len() as u64;
    plan.single_top_level = Some(root.name.to_owned());
    Ok(())
}

/// Extract into one new directory with the default layout. `Err` means no
/// destination was created by this invocation. Once creation succeeds, every
/// normal outcome is a report, including failure/cancellation with retained
/// completed and partial files.
pub fn extract_archive(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    destination: &Path,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<ExtractionReport, ArchiveError> {
    extract_archive_with(
        snapshot,
        selection,
        destination,
        &ExtractionOptions::default(),
        limits,
        cancel,
        progress,
    )
}

/// Extract with explicit placement, layout and conflict choices. `Err` means
/// nothing was written: for a new directory, it was not created; for an
/// existing one, a blocked output or a failed check stopped the job first.
pub fn extract_archive_with(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    destination: &Path,
    options: &ExtractionOptions,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<ExtractionReport, ArchiveError> {
    #[cfg(test)]
    {
        extract_impl(
            snapshot,
            selection,
            destination,
            options,
            limits,
            cancel,
            progress,
            None,
        )
    }
    #[cfg(not(test))]
    {
        extract_impl(
            snapshot,
            selection,
            destination,
            options,
            limits,
            cancel,
            progress,
        )
    }
}

/// When [`extract_archive_reviewed`] stops for a review.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewPoint {
    /// Before anything is written.
    Always,
    /// Only when something in the destination needs a choice.
    OnConflicts,
}

/// What the user chose in a review that holds an extraction.
#[derive(Clone, Debug, PartialEq)]
pub enum ReviewAnswer {
    /// Extract with these options: the reviewed ones, with any choices
    /// made in the review for what exists.
    Extract(ExtractionOptions),
    /// Check the destination with these options and review the result.
    Review(ExtractionOptions),
}

/// How [`extract_archive_reviewed`] ended.
#[derive(Debug)]
pub enum Reviewed {
    /// Nothing was held: the review to show, as [`preview_extraction`]
    /// returns it. Extracting after it starts a new extraction.
    Preview(Box<ExtractionPreview>),
    /// The extraction ran, after any review.
    Extracted(Box<ExtractionReport>),
}

/// Extract as [`extract_archive_with`] does, or with [`ReviewPoint::Always`]
/// review first as [`preview_extraction`] does, without decoding a solid
/// archive twice.
///
/// Under Apply and Leave Out the `._` members are read before the plan. In
/// a solid 7z block or a solid RAR that read keeps the selected files it
/// decodes on its way, in a hidden stage, and holds its stream open after
/// the last member. `review` is then called on this thread with the plan
/// checked against the destination, at `point`, and the extraction waits
/// for the answer, which may change the conflict choices or ask for another
/// review. An error from `review`, such as [`ArchiveError::Cancelled`],
/// ends the extraction with nothing written and the stage removed. An
/// answer that changes the destination, the placement or what happens to
/// the members lets the read go and starts over.
///
/// Without such a read nothing is held and `review` is not called: with
/// [`ReviewPoint::Always`] the review is returned to be shown, and with
/// [`ReviewPoint::OnConflicts`] the extraction runs, and fails with
/// [`ArchiveError::OutputConflicts`] where something needs a choice.
///
/// With `choose`, the caller makes the choice for the `._` members once they
/// are read, instead of `options.apple_double`. It is called on this thread,
/// at most once and before any review, with how many of the selected entries
/// are macOS metadata. Its answer goes on from the same read, whatever it
/// is. A selection with none takes the system's default and does not call
/// it. An error from it ends the extraction as one from `review` does.
#[allow(clippy::too_many_arguments)]
pub fn extract_archive_reviewed(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    destination: &Path,
    options: &ExtractionOptions,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
    point: ReviewPoint,
    review: &mut dyn FnMut(ExtractionPreview) -> Result<ReviewAnswer, ArchiveError>,
    choose: Option<&mut dyn FnMut(u64) -> Result<AppleDoubleChoice, ArchiveError>>,
) -> Result<Reviewed, ArchiveError> {
    let mut started = Instant::now();
    progress(checking());
    let mut options = options.clone();
    if choose.is_some() {
        options.apple_double = AppleDoubleChoice::default();
    }
    check_options(&options)?;
    let archive = snapshot;
    let below = Below::of(archive, selection, options.names);
    let snapshot = &*below.snapshot;
    let mut target = spool_target(destination, &options);
    // Each answer but Leave Out reads the members again.
    target.reads_members |= choose.is_some();
    let read = read_involved_members(
        snapshot,
        selection,
        Layout::from(&options),
        limits,
        cancel,
        started,
        &mut *progress,
        Some(target),
    )?;
    if let Some(choose) = choose {
        let count = read.metadata_selected(snapshot);
        if count > 0 {
            options.apple_double = choose(count)?;
            cancel.check()?;
            // The time the question was open is not the extraction's.
            started = Instant::now();
        }
    }
    let Selected {
        selection: selected,
        warnings,
        spool,
    } = read.select(snapshot, selection, options.apple_double);
    let Some(spool) = spool else {
        return match point {
            ReviewPoint::Always => preview_selected(
                &below,
                &selected,
                destination,
                &options,
                limits,
                cancel,
                started,
                warnings,
                #[cfg(target_os = "macos")]
                progress,
            )
            .map(|(preview, _)| Reviewed::Preview(Box::new(preview))),
            ReviewPoint::OnConflicts => extract_selected(
                snapshot,
                &selected,
                (destination, None),
                &options,
                (limits, cancel, started),
                progress,
                warnings,
                None,
                #[cfg(test)]
                None,
            )
            .map(|report| Reviewed::Extracted(Box::new(below.counted(report)))),
        };
    };
    let mut ask = point == ReviewPoint::Always;
    loop {
        let (preview, _) = preview_selected(
            &below,
            &selected,
            destination,
            &options,
            limits,
            cancel,
            started,
            warnings.clone(),
            #[cfg(target_os = "macos")]
            progress,
        )?;
        if !ask && preview.blocked == 0 {
            break;
        }
        let (next, again) = match review(preview)? {
            ReviewAnswer::Extract(next) => (next, false),
            ReviewAnswer::Review(next) => (next, true),
        };
        cancel.check()?;
        // The time the review was open is not the extraction's.
        started = Instant::now();
        check_options(&next)?;
        // The selection was made for the choice that the review showed.
        if next.apple_double != options.apple_double
            || next.names != options.names
            || !spool.serves(destination, &next)
        {
            drop(spool);
            return if again {
                preview_extraction_with_progress(
                    archive,
                    selection,
                    destination,
                    &next,
                    limits,
                    cancel,
                    progress,
                )
                .map(Box::new)
                .map(Reviewed::Preview)
            } else {
                extract_archive_with(
                    archive,
                    selection,
                    destination,
                    &next,
                    limits,
                    cancel,
                    progress,
                )
                .map(Box::new)
                .map(Reviewed::Extracted)
            };
        }
        options = next;
        ask = again;
    }
    // The last preview counted this exact selection with these options.
    // Validate it again before writing without restarting the counter.
    #[cfg(target_os = "macos")]
    let progress = &mut |sample: ExtractionProgress| {
        if sample.phase != ExtractionPhase::Checking {
            progress(sample);
        }
    };
    extract_selected(
        snapshot,
        &selected,
        (destination, None),
        &options,
        (limits, cancel, started),
        progress,
        warnings,
        Some(spool),
        #[cfg(test)]
        None,
    )
    .map(|report| Reviewed::Extracted(Box::new(below.counted(report))))
}

/// Plan an extraction and check it against the destination without writing.
pub fn preview_extraction(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    destination: &Path,
    options: &ExtractionOptions,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
) -> Result<ExtractionPreview, ArchiveError> {
    preview_extraction_with_progress(
        snapshot,
        selection,
        destination,
        options,
        limits,
        cancel,
        &mut |_| {},
    )
}

/// [`preview_extraction`], reporting the work that takes time, reading the
/// AppleDouble members it involves, to `progress`.
pub fn preview_extraction_with_progress(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    destination: &Path,
    options: &ExtractionOptions,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<ExtractionPreview, ArchiveError> {
    preview_extraction_outputs(
        snapshot,
        selection,
        destination,
        options,
        limits,
        cancel,
        progress,
    )
    .map(|(preview, _)| preview)
}

/// Also return the entries behind the preview, including new files that the
/// summary only counts. Keep the two together so a host never has to guess
/// which names survived flattening, filtering or a destination collision.
/// The writer still rechecks the destination before it places any output.
pub fn preview_extraction_outputs(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    destination: &Path,
    options: &ExtractionOptions,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<(ExtractionPreview, Vec<PlannedExtractionEntry>), ArchiveError> {
    let started = Instant::now();
    check_options(options)?;
    let below = Below::of(snapshot, selection, options.names);
    let snapshot = &*below.snapshot;
    let layout = Layout::from(options);
    let Selected {
        selection,
        warnings,
        ..
    } = apple_double_selection(
        snapshot, selection, layout, limits, cancel, started, progress, None,
    )?;
    preview_selected(
        &below,
        &selection,
        destination,
        options,
        limits,
        cancel,
        started,
        warnings,
        #[cfg(target_os = "macos")]
        progress,
    )
}

/// Why entries among `skipped` were left out because of their paths.
fn path_notes(skipped: &[SkippedOutput], limits: &ExtractionLimits) -> Vec<String> {
    let mut reasons = damaged::Reasons::default();
    for output in skipped {
        if output.reason == SkipReason::UnsafePath
            && let Err(ArchiveError::UnsafeEntryPath { reason, .. }) = check_reach(
                output.entry_id.unwrap_or_default(),
                output.path.trim_end_matches('/'),
                limits,
            )
        {
            reasons.add(&reason, &output.path);
        }
    }
    reasons.notes(damaged::NOT_READ, damaged::NOT_READ, "")
}

/// What the provider says about the files of `plan`, each note once.
fn extraction_notes<'a>(
    snapshot: &'a ArchiveSnapshot,
    plan: &'a ExtractionPlan,
    limits: &ExtractionLimits,
) -> impl Iterator<Item = String> + 'a {
    let mut seen = HashSet::new();
    plan.entries
        .iter()
        .filter_map(|entry| snapshot.session.extraction_note(entry.entry_id))
        .filter(move |note| seen.insert(*note))
        .map(str::to_owned)
        .chain(snapshot.cautions.iter().cloned())
        .chain(snapshot.session.cautions())
        .chain(unread_notes(snapshot, plan))
        .chain(path_notes(&plan.skipped, limits))
}

/// Why entries of `plan` were left out because they cannot be read.
fn unread_notes(snapshot: &ArchiveSnapshot, plan: &ExtractionPlan) -> Vec<String> {
    let mut reasons = damaged::Reasons::default();
    for output in &plan.skipped {
        let Some(id) = output
            .entry_id
            .filter(|_| output.reason == SkipReason::NotRead)
        else {
            continue;
        };
        if let Some(reason) = snapshot.session.unread_reason(id) {
            reasons.add(&reason, &output.path);
        }
    }
    reasons.notes(
        damaged::NOT_READ,
        damaged::NOT_READ,
        "Their details say why.",
    )
}

/// What extracting `selection`, whose members are read, into `destination`
/// would do, for its review. `unread_metadata` warns about members that
/// could not be read.
#[allow(clippy::too_many_arguments)]
fn preview_selected(
    below: &Below<'_>,
    selection: &ExtractionSelection,
    destination: &Path,
    options: &ExtractionOptions,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    started: Instant,
    unread_metadata: Vec<String>,
    #[cfg(target_os = "macos")] progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<(ExtractionPreview, Vec<PlannedExtractionEntry>), ArchiveError> {
    let snapshot = &*below.snapshot;
    let layout = Layout::at(destination, options);
    #[cfg(target_os = "macos")]
    let mut plan = counted_plan(
        snapshot, selection, limits, cancel, started, layout, progress,
    )?;
    #[cfg(not(target_os = "macos"))]
    let mut plan = prepare_plan(snapshot, selection, limits, cancel, started, layout)?;
    let settled = settle_names(&mut plan, snapshot, destination, (options, false), || {
        check_job(started, limits, cancel)
    })?;
    let options = &*settled;
    let mut stream_limits = limits.stream.clone();
    stream_limits.operation_timeout = stream_limits
        .operation_timeout
        .saturating_sub(started.elapsed());
    let mut stream = begin_stream(snapshot, &stream_limits, cancel)?;
    stream.preflight_entries(
        &mut plan
            .entries
            .iter()
            .map(|entry| entry.entry_id)
            .chain(apple_double::AppleDoubles::reads(&plan)),
    )?;
    // Review must refuse a mark that execution would fail to read or carry.
    if cfg!(target_os = "macos") || !options.leave_out_download_mark {
        let _ = stream.download_mark()?;
    }
    stream.finish()?;
    // `path` is the folder that `root` opens: for a new directory, the
    // parent it is created in.
    let (destination_path, path, root, source) = match options.placement {
        Placement::NewDirectory => {
            let target = DestinationParent::open(
                destination,
                "choose a new directory under an existing parent",
            )?;
            require_absent_extraction_target(&target)?;
            (target.path, target.parent_path, target.parent, None)
        }
        Placement::ExistingDirectory => {
            let existing = ExistingRoot::open(destination)?;
            (
                existing.path.clone(),
                existing.path,
                existing.dir,
                Some(ProtectedInputs::new(snapshot)?),
            )
        }
    };
    let homes = StageHomes::new(&path);
    let walk = preflight(
        &plan,
        (&root, source.as_ref()),
        options,
        snapshot,
        (limits, cancel, started),
        &homes,
    )?;
    // Ask for a password before the questions of the review. While items
    // still need a choice nobody knows which files are read, and the
    // extraction checks it after the answers.
    if walk.blocked == 0 {
        let skipped = skipped_entries(&walk.items);
        check_password(snapshot, &plan, &skipped, options, &stream_limits, cancel)?;
    }
    let metadata = if options.preserve_metadata {
        // A folder made without a stage keeps the file system's metadata;
        // the warning about its folder says why.
        let excluded: HashSet<_> = walk
            .items
            .iter()
            .filter(|item| {
                matches!(
                    item.action,
                    OutputAction::Merge | OutputAction::Skip { .. } | OutputAction::Blocked { .. }
                )
            })
            .filter_map(|item| item.entry_id)
            .chain(walk.unstaged.iter().copied())
            .collect();
        let planned: HashSet<EntryId> = plan.entries.iter().map(|entry| entry.entry_id).collect();
        let mut entries = Vec::new();
        for entry in &plan.entries {
            check_job(started, limits, cancel)?;
            // A link gets no metadata of its own, and a hard link to a file
            // this extraction writes shares that file's.
            let shared = matches!(
                entry_by_id(snapshot, entry.entry_id)?.link,
                Some(EntryLink::HardLink { source }) if planned.contains(&source)
            );
            if !excluded.contains(&entry.entry_id) && entry.kind != EntryKind::Symlink && !shared {
                entries.push(ExtractionMetadataItem {
                    entry_id: entry.entry_id,
                    path: entry.path.clone(),
                    metadata: ExtractionEntryMetadata::from_entry(
                        entry_by_id(snapshot, entry.entry_id)?,
                        options.access,
                    ),
                });
            }
        }
        Some(entries)
    } else {
        None
    };
    let apple_double = apple_double::review(&plan, &walk.items, options.placement);
    let notes: Vec<_> = extraction_notes(snapshot, &plan, limits).collect();
    let relative_paths = below.planned(&plan, &walk.items);
    let preview = ExtractionPreview {
        snapshot_id: plan.snapshot_id,
        metadata_revision: plan.metadata_revision,
        destination: destination_path.to_string_lossy().into_owned(),
        placement: options.placement,
        created: walk.created,
        creations: if options.list_outputs {
            proposed_creations(plan.outputs, &walk.items[plan.skipped.len()..], || {
                check_job(started, limits, cancel)
            })?
        } else {
            Vec::new()
        },
        items: walk.items,
        blocked: walk.blocked,
        changed_names: plan.changed_names,
        relative_paths,
        guessed_names: below.guessed.clone(),
        total_bytes: plan.total_bytes,
        metadata,
        metadata_policy: options.metadata_policy(snapshot),
        apple_double,
        single_top_level: plan.single_top_level,
        warnings: notes
            .into_iter()
            .chain(unread_metadata)
            .chain(homes.take_warnings())
            .collect(),
    };
    // A folder kept beside an existing folder changes every child path,
    // including new children that have no separate decision in the preview.
    let renamed: HashMap<_, _> = preview
        .items
        .iter()
        .filter_map(|item| match &item.action {
            OutputAction::KeepBoth { written } if item.directory => {
                Some((item.path.as_str(), written.as_str()))
            }
            _ => None,
        })
        .collect();
    if !renamed.is_empty() {
        for entry in &mut plan.entries {
            check_job(started, limits, cancel)?;
            entry.path = written_path(&entry.path, &renamed);
        }
    }
    Ok((preview, plan.entries))
}

fn check_options(options: &ExtractionOptions) -> Result<(), ArchiveError> {
    if options.preserve_metadata && (options.access == OutputAccess::Private || options.new_times) {
        return Err(ArchiveError::Unsupported(
            "restoring exact metadata conflicts with private permissions or new timestamps".into(),
        ));
    }
    if !options.files.applies_to_files() {
        return Err(ArchiveError::Unsupported(
            "merge applies to folders; choose stop, skip, replace, keep-both or keep-newer for files"
                .into(),
        ));
    }
    if !options.folders.applies_to_folders() {
        return Err(ArchiveError::Unsupported(
            "replace and keep-newer apply to files; choose merge, skip, keep-both or stop for folders"
                .into(),
        ));
    }
    Ok(())
}

/// Those of `choices` whose paths are not in `plan`. The others must fit the
/// kinds of their outputs.
fn unknown_choices<'o>(
    plan: &ExtractionPlan,
    choices: Vec<(&'o String, &'o ConflictChoice)>,
) -> Result<Vec<(&'o String, &'o ConflictChoice)>, ArchiveError> {
    let mut unknown = Vec::new();
    if choices.is_empty() {
        return Ok(unknown);
    }
    let kinds: HashMap<&str, bool> = plan
        .outputs
        .iter()
        .map(|node| (node.path.as_str(), node.directory))
        .collect();
    for (path, choice) in choices {
        match kinds.get(path.as_str()) {
            None => unknown.push((path, choice)),
            Some(true) if !choice.applies_to_folders() => {
                return Err(ArchiveError::Unsupported(format!(
                    "{path} is a folder; choose merge, skip, keep-both or stop"
                )));
            }
            Some(false) if !choice.applies_to_files() => {
                return Err(ArchiveError::Unsupported(format!(
                    "{path} is a file; choose stop, skip, replace, keep-both or keep-newer"
                )));
            }
            _ => {}
        }
    }
    Ok(unknown)
}

fn require_absent_extraction_target(target: &DestinationParent) -> Result<(), ArchiveError> {
    match target.parent.symlink_metadata(&target.leaf) {
        Ok(_) => Err(target.exists_error()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// An existing destination directory and the identity it had when opened.
struct ExistingRoot {
    path: PathBuf,
    dir: Dir,
    identity: Handle,
}

impl ExistingRoot {
    fn open(destination: &Path) -> Result<Self, ArchiveError> {
        let invalid = || ArchiveError::InvalidDestination("choose an existing folder".into());
        if destination.as_os_str().is_empty() {
            return Err(invalid());
        }
        let path = if destination.is_absolute() {
            destination.to_owned()
        } else {
            std::env::current_dir()?.join(destination)
        };
        // The chosen folder itself may be reached through a link, as the
        // user picked it; nothing below it is followed.
        let dir = Dir::open_ambient_dir(&path, ambient_authority()).map_err(|error| match error
            .kind()
        {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => invalid(),
            _ => super::destination::extraction_folder_error(error),
        })?;
        let identity = directory_identity(&dir)?;
        Ok(Self {
            path,
            dir,
            identity,
        })
    }

    /// Fail unless the chosen path still names the opened folder, links
    /// followed as when it was opened.
    fn verify(&self) -> Result<(), ArchiveError> {
        // One `stat` on Unix: an extraction checks this before each entry.
        #[cfg(unix)]
        let same = path_is(&self.path, &self.identity);
        #[cfg(not(unix))]
        let same = {
            let current = Dir::open_ambient_dir(&self.path, ambient_authority())
                .map_err(|_| ArchiveError::DestinationChanged)?;
            directory_identity(&current)? == self.identity
        };
        if !same {
            return Err(ArchiveError::DestinationChanged);
        }
        Ok(())
    }
}

/// The opened archive's identity. Replace and Keep Newer never take the name
/// of the archive being read, which an Extract Here next to it could reach.
fn source_identity(snapshot: &ArchiveSnapshot) -> Result<Handle, ArchiveError> {
    let path = snapshot.path();
    super::source::identity_at(path).map_err(|error| super::source::look_failed(path, true, error))
}

/// Keep the opened archive pinned. Its other files, and those of the archives
/// that it is in, are looked up when there is a file to replace.
struct ProtectedInputs {
    archive: Handle,
    files: SourceFiles,
    known: OnceLock<super::stamp::KnownFiles>,
}

impl ProtectedInputs {
    fn new(snapshot: &ArchiveSnapshot) -> Result<Self, ArchiveError> {
        Ok(Self {
            archive: source_identity(snapshot)?,
            files: SourceFiles::of(snapshot).without(snapshot.path()),
            known: OnceLock::new(),
        })
    }

    fn contains(&self, file: &Handle) -> Result<bool, ArchiveError> {
        if *file == self.archive {
            return Ok(true);
        }
        let known = self.known.get_or_init(|| self.files.known());
        known.contains(file.as_file())
    }
}

/// Turn a replacement of the source archive, or of another name for it,
/// into a block. A link is replaced itself, so it never counts.
fn guard_source(
    decision: Decision,
    directory: &Dir,
    name: &str,
    source: &ProtectedInputs,
) -> Result<Decision, ArchiveError> {
    // A file that only asks for a choice is checked too, so the choices
    // offered for it never include Replace.
    if !matches!(
        decision,
        Decision::Replace | Decision::Blocked(BlockReason::Exists)
    ) {
        return Ok(decision);
    }
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    let is_source = match directory.open_with(native(name), &options) {
        Ok(file) => source.contains(&Handle::from_file(file.into_std())?)?,
        // A file this process cannot open is not the archive it is reading.
        Err(_) => false,
    };
    Ok(if is_source {
        Decision::Blocked(BlockReason::SourceArchive)
    } else {
        decision
    })
}

/// The parent folder and the name of an output path.
fn split_path(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

/// Open the folder at `path` below `root` without following links.
fn open_path(root: &Dir, path: &str) -> Result<Dir, ArchiveError> {
    if let Some(directory) = open_beneath(root, path) {
        return Ok(directory);
    }
    let mut directory = root.try_clone()?;
    for component in path.split('/').filter(|component| !component.is_empty()) {
        directory = open_search_directory(&directory, component)?;
    }
    Ok(directory)
}

/// Open the folder at `path` below `root` with one call, where the
/// system refuses a link and a `..` anywhere in the path: Linux 5.6 and
/// later with `openat2` and `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS`, and
/// macOS 11 and later, ArcForge's minimum, with `O_NOFOLLOW_ANY`. An
/// extraction opens the folder of each entry this way instead of one
/// component at a time. `None` where the call is not made or fails: the
/// walk in [`open_path`] then opens the folder, or reports what it
/// reports, so a refusal reads the same either way.
fn open_beneath(root: &Dir, path: &str) -> Option<Dir> {
    beneath(root, path, Beneath::Search)
        .ok()
        .flatten()
        .map(Dir::from_std_file)
}

fn create_beneath(root: &Dir, path: &str, mode: u32) -> io::Result<Option<File>> {
    Ok(beneath(root, path, Beneath::Create(mode))?.map(File::from_std))
}

#[derive(Clone, Copy)]
enum Beneath {
    Search,
    /// With these permissions, less the umask.
    #[cfg_attr(not(unix), allow(dead_code))]
    Create(u32),
}

/// Open an existing directory or create an exclusive file in one
/// lookup. Only fall back for unsupported calls and paths that need a walk.
/// In particular, never retry a creation that found a conflicting name.
fn beneath(root: &Dir, path: &str, intent: Beneath) -> io::Result<Option<std::fs::File>> {
    if path.is_empty()
        || path
            .split('/')
            .any(|component| matches!(component, "" | "." | ".."))
    {
        return Ok(None);
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use rustix::fs::{Mode, OFlags};
        use rustix::io::Errno;

        #[cfg(target_os = "linux")]
        let search = OFlags::PATH | OFlags::DIRECTORY;
        #[cfg(target_os = "macos")]
        let search = OFlags::RDONLY | OFlags::DIRECTORY;
        let (flags, mode) = match intent {
            Beneath::Search => (search, Mode::empty()),
            Beneath::Create(mode) => (
                OFlags::RDWR | OFlags::CREATE | OFlags::EXCL,
                Mode::from_bits_truncate(mode as _),
            ),
        };
        let flags = flags | OFlags::CLOEXEC;
        #[cfg(target_os = "linux")]
        let result = {
            use rustix::fs::{ResolveFlags, openat2};
            use std::sync::atomic::{AtomicBool, Ordering};
            static MISSING: AtomicBool = AtomicBool::new(false);
            if MISSING.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let resolve =
                ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS;
            match openat2(
                root,
                &*native(path),
                flags | OFlags::NOFOLLOW,
                mode,
                resolve,
            ) {
                Err(Errno::NOSYS) => {
                    MISSING.store(true, Ordering::Relaxed);
                    return Ok(None);
                }
                // A sandbox can deny openat2. Keep the existing component walk.
                Err(Errno::PERM) => return Ok(None),
                result => result,
            }
        };
        #[cfg(target_os = "macos")]
        let result = {
            if !nofollow_any() {
                return Ok(None);
            }
            // NOFOLLOW_ANY also covers the leaf. Adding NOFOLLOW is invalid.
            rustix::fs::openat(root, &*native(path), flags | OFlags::NOFOLLOW_ANY, mode)
        };
        match result {
            Ok(fd) => Ok(Some(fd.into())),
            Err(Errno::NAMETOOLONG) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (root, intent);
        Ok(None)
    }
}

/// Whether this macOS honors `O_NOFOLLOW_ANY`: macOS 11, Darwin 20, and
/// later. An older kernel may ignore the flag and follow links, so a build
/// of the library for an older system takes the walk there.
#[cfg(target_os = "macos")]
fn nofollow_any() -> bool {
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SUPPORTED.get_or_init(|| darwin_major(rustix::system::uname().release()) >= Some(20))
}

/// The major version of a Darwin release such as `20.6.0`.
#[cfg(any(target_os = "macos", test))]
fn darwin_major(release: &std::ffi::CStr) -> Option<u32> {
    let release = release.to_str().ok()?;
    release.split('.').next()?.parse().ok()
}

fn conflict_error(count: u64, paths: Vec<String>) -> ArchiveError {
    ArchiveError::OutputConflicts { count, paths }
}

/// The paths a blocked-conflict error names before it says "and N more".
const NAMED_CONFLICTS: usize = 10;

struct Walk {
    created: u64,
    items: Vec<PreviewItem>,
    blocked: u64,
    /// New folders with metadata that no stage can be made for. They are
    /// created in place, and their metadata is not restored.
    unstaged: HashSet<EntryId>,
}

#[derive(Clone, Copy)]
enum PlannedFolder<'a> {
    Existing,
    /// A new folder on the same volume as this nearest existing ancestor.
    New(&'a str),
    Skipped,
}

fn preview_parent<'a>(
    root: &Dir,
    parent: &str,
    opened: &'a mut Option<(String, Dir)>,
) -> Result<&'a Dir, ArchiveError> {
    if opened.as_ref().is_none_or(|(path, _)| path != parent) {
        *opened = Some((parent.to_owned(), open_path(root, parent)?));
    }
    Ok(&opened.as_ref().expect("opened above").1)
}

fn directory_needs_staging(
    options: &ExtractionOptions,
    snapshot: &ArchiveSnapshot,
    entry: Option<EntryId>,
) -> bool {
    options.preserve_metadata
        && entry
            .and_then(|id| snapshot.entry(id))
            .is_some_and(|entry| {
                ExtractionEntryMetadata::from_entry(entry, options.access).has_restorable_fields()
            })
}

/// The folders with metadata of a new destination below `parent` that
/// cannot be staged, with a warning when there are any. Every folder of the
/// new destination shares its file system and inherited ACL, so either all
/// of them can be staged or none.
#[cfg(unix)]
fn check_new_directory_staging(
    plan: &ExtractionPlan,
    parent: &Dir,
    (options, snapshot): (&ExtractionOptions, &ArchiveSnapshot),
    homes: &StageHomes,
    check: impl Fn() -> Result<(), ArchiveError>,
) -> Result<HashSet<EntryId>, ArchiveError> {
    let mut pinned = HashSet::new();
    if options.preserve_metadata {
        for node in &plan.outputs {
            check()?;
            if node.directory && directory_needs_staging(options, snapshot, node.entry) {
                pinned.extend(node.entry);
            }
        }
    }
    if !pinned.is_empty() {
        let path = homes.absolute("");
        if let Err(message) = homes.probe_below(parent, &path)? {
            homes.note_unavailable(parent, &path, &message);
            return Ok(pinned);
        }
    }
    Ok(HashSet::new())
}

/// Check every output against the destination as it is now. A stage that
/// `homes` cannot place is noted there: a replacement is then skipped, and a
/// folder is created without its metadata.
fn preflight(
    plan: &ExtractionPlan,
    root: (&Dir, Option<&ProtectedInputs>),
    options: &ExtractionOptions,
    snapshot: &ArchiveSnapshot,
    (limits, cancel, started): (&ExtractionLimits, &CancellationToken, Instant),
    _homes: &StageHomes,
) -> Result<Walk, ArchiveError> {
    #[cfg(unix)]
    let homes = _homes;
    let mut walk = Walk {
        created: 0,
        items: plan
            .skipped
            .iter()
            .map(|skipped| PreviewItem {
                #[cfg(target_os = "macos")]
                observed: None,
                entry_id: skipped.entry_id,
                path: skipped.path.clone(),
                directory: skipped.entry_id.is_none_or(|id| {
                    snapshot
                        .entry(id)
                        .is_some_and(|entry| entry.kind == EntryKind::Directory)
                }),
                existing: None,
                action: OutputAction::Skip {
                    reason: skipped.reason,
                },
            })
            .collect(),
        blocked: 0,
        unstaged: HashSet::new(),
    };
    let (root, source) = root;
    let Some(source) = source else {
        #[cfg(unix)]
        {
            walk.unstaged =
                check_new_directory_staging(plan, root, (options, snapshot), homes, || {
                    check_job(started, limits, cancel)
                })?;
        }
        walk.created = plan.outputs.len() as u64;
        return Ok(walk);
    };
    let mut reserved: HashSet<String> = plan
        .outputs
        .iter()
        .map(|node| plan.rules.key(&node.path))
        .collect();
    let mut folders = HashMap::<&str, PlannedFolder<'_>>::new();
    let mut opened: Option<(String, Dir)> = None;
    for node in &plan.outputs {
        check_job(started, limits, cancel)?;
        let (parent, name) = split_path(&node.path);
        let parent_state = if parent.is_empty() {
            PlannedFolder::Existing
        } else {
            folders
                .get(parent)
                .copied()
                .expect("outputs list parents before children")
        };
        let item = |existing: Option<super::placement::Existing>, action| PreviewItem {
            entry_id: node.entry,
            path: node.path.clone(),
            directory: node.directory,
            existing: existing.map(|item| item.kind),
            #[cfg(target_os = "macos")]
            observed: existing.map(|item| item.observed),
            action,
        };
        #[cfg(unix)]
        let pinned = node.directory && directory_needs_staging(options, snapshot, node.entry);
        let state = match parent_state {
            PlannedFolder::Skipped => {
                walk.items.push(item(
                    None,
                    OutputAction::Skip {
                        reason: SkipReason::InSkippedFolder,
                    },
                ));
                parent_state
            }
            PlannedFolder::New(_volume_at) => {
                #[cfg(unix)]
                if pinned {
                    let directory = preview_parent(root, _volume_at, &mut opened)?;
                    let at = homes.absolute(_volume_at);
                    if let Err(message) = homes.probe_below(directory, &at)? {
                        homes.note_unavailable(directory, &homes.absolute(parent), &message);
                        walk.unstaged.extend(node.entry);
                    }
                }
                walk.created += 1;
                parent_state
            }
            PlannedFolder::Existing => {
                let directory = preview_parent(root, parent, &mut opened)?;
                let choice = options.choice(&node.path, node.directory);
                // What got a new name since it was given is not in the way:
                // the output gets the next one when it is written.
                let gets_number = node.new_name && choice != ConflictChoice::Skip;
                match probe(directory, name)?.filter(|_| !gets_number) {
                    None => {
                        #[cfg(unix)]
                        if pinned && !probe_stage(homes, directory, parent)? {
                            walk.unstaged.extend(node.entry);
                        }
                        walk.created += 1;
                        PlannedFolder::New(parent)
                    }
                    Some(existing) => {
                        let time = node
                            .entry
                            .and_then(|id| snapshot.entry(id))
                            .map(|entry| entry.modified_time)
                            .unwrap_or_default();
                        let found = Some(existing);
                        #[cfg(target_os = "macos")]
                        let choice = if options
                            .reviewed_targets
                            .get(&node.path)
                            .is_some_and(|(entry, _)| *entry != node.entry)
                        {
                            ConflictChoice::Stop
                        } else {
                            choice
                        };
                        let decision =
                            options.decide_at(&node.path, choice, node.directory, &existing, time);
                        match guard_source(decision, directory, name, source)? {
                            Decision::Merge => {
                                walk.items.push(item(found, OutputAction::Merge));
                                PlannedFolder::Existing
                            }
                            Decision::Replace => {
                                #[cfg(unix)]
                                let action = if !private_stage_volume(directory)?
                                    || probe_stage(homes, directory, parent)?
                                {
                                    OutputAction::Replace
                                } else {
                                    walk.blocked += 1;
                                    OutputAction::Blocked {
                                        reason: BlockReason::StageUnavailable,
                                    }
                                };
                                #[cfg(not(unix))]
                                let action = OutputAction::Replace;
                                walk.items.push(item(found, action));
                                PlannedFolder::Skipped
                            }
                            Decision::KeepBoth => {
                                #[cfg(unix)]
                                if pinned && !probe_stage(homes, directory, parent)? {
                                    walk.unstaged.extend(node.entry);
                                }
                                let candidate = keep_both_candidate(
                                    directory,
                                    (name, &plan.rules.to_number(name, node.directory)),
                                    node.directory,
                                    |candidate| {
                                        !reserved
                                            .contains(&plan.rules.key(&join(parent, candidate)))
                                    },
                                )?;
                                let written = join(parent, &candidate);
                                reserved.insert(plan.rules.key(&written));
                                walk.items
                                    .push(item(found, OutputAction::KeepBoth { written }));
                                PlannedFolder::New(parent)
                            }
                            Decision::Skip(reason) => {
                                walk.items.push(item(found, OutputAction::Skip { reason }));
                                PlannedFolder::Skipped
                            }
                            Decision::Blocked(reason) => {
                                walk.blocked += 1;
                                walk.items
                                    .push(item(found, OutputAction::Blocked { reason }));
                                PlannedFolder::Skipped
                            }
                        }
                    }
                }
            }
        };
        if node.directory {
            folders.insert(&node.path, state);
        }
    }
    Ok(walk)
}

/// Whether a stage for output renamed into `directory`, the output folder
/// at `path`, could be made. When it could not, `homes` notes why.
#[cfg(unix)]
fn probe_stage(homes: &StageHomes, directory: &Dir, path: &str) -> io::Result<bool> {
    let folder = homes.absolute(path);
    let result = homes.probe(directory, &folder)?;
    if let Err(message) = &result {
        homes.note_unavailable(directory, &folder, message);
    }
    Ok(result.is_ok())
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TestStage {
    ParentOpened,
    DestinationOpened,
    BeforeEntry(EntryId),
    /// A file sink write, numbered from one for each entry.
    BeforeWrite {
        entry_id: EntryId,
        number: usize,
    },
    /// A replacement's new copy is complete, just before the rename.
    BeforeReplace(EntryId),
    /// The flush of a file on a network destination. An error here stands
    /// for an error the flush reports.
    Flush(EntryId),
    /// The time restored on a file is set again after a member stored
    /// after it was applied. An error here stands for an error setting it.
    RestoreTimeAgain,
}
#[cfg(test)]
type TestHook<'a> = &'a dyn Fn(TestStage) -> io::Result<()>;

/// Exercise errors from the actual file sink, including failures after earlier
/// writes succeeded. This wrapper and the hook do not exist in production.
#[cfg(test)]
struct TestWriter<'a> {
    file: &'a mut File,
    entry_id: EntryId,
    writes: usize,
    hook: Option<TestHook<'a>>,
}

#[cfg(test)]
impl io::Write for TestWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.writes += 1;
        if let Some(hook) = self.hook {
            hook(TestStage::BeforeWrite {
                entry_id: self.entry_id,
                number: self.writes,
            })?;
        }
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// The destination being written: a directory this job creates, or an
/// existing one.
enum Root {
    New(DestinationParent),
    Existing(ExistingRoot),
}

impl Root {
    fn path(&self) -> &Path {
        match self {
            Self::New(target) => &target.path,
            Self::Existing(existing) => &existing.path,
        }
    }

    /// Open the destination. `identity` is the created directory's identity,
    /// recorded here for a new directory.
    fn open(&self, identity: &mut Option<Handle>) -> Result<Dir, ArchiveError> {
        match self {
            Self::New(target) => {
                let dir = target.parent.open_dir_nofollow(&target.leaf)?;
                *identity = Some(directory_identity(&dir)?);
                Ok(dir)
            }
            Self::Existing(existing) => Ok(existing.dir.try_clone()?),
        }
    }

    fn verify(&self, identity: Option<&Handle>) -> Result<(), ArchiveError> {
        match (self, identity) {
            (Self::New(target), Some(identity)) => {
                target.verify_directory(Path::new(&target.leaf), identity)
            }
            (Self::New(_), None) => Err(ArchiveError::DestinationChanged),
            (Self::Existing(existing), _) => existing.verify(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn extract_impl(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    destination: &Path,
    options: &ExtractionOptions,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
    #[cfg(test)] hook: Option<TestHook<'_>>,
) -> Result<ExtractionReport, ArchiveError> {
    let started = Instant::now();
    progress(checking());
    check_options(options)?;
    let below = Below::of(snapshot, selection, options.names);
    let snapshot = &*below.snapshot;
    let Selected {
        selection,
        warnings,
        spool,
    } = apple_double_selection(
        snapshot,
        selection,
        Layout::from(options),
        limits,
        cancel,
        started,
        &mut *progress,
        Some(spool_target(destination, options)),
    )?;
    extract_selected(
        snapshot,
        &selection,
        (destination, None),
        options,
        (limits, cancel, started),
        progress,
        warnings,
        spool,
        #[cfg(test)]
        hook,
    )
    .map(|report| below.counted(report))
}

// Folder rules and duplicate names can require another pass. A repeated
// prefix adds no work to the count shown to the user. No names, byte
// totals or output counts are known to be final during this phase.
#[cfg(target_os = "macos")]
fn counted_plan(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    started: Instant,
    layout: Layout<'_>,
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<ExtractionPlan, ArchiveError> {
    use std::cell::{Cell, RefCell};
    use std::time::Duration;

    let last = Cell::new(None::<(usize, Instant)>);
    let publish = RefCell::new(progress);
    let checked = |count, finished: bool| {
        let now = Instant::now();
        if last.get().is_some_and(|(previous, at)| {
            count <= previous || (!finished && now.duration_since(at) < Duration::from_millis(100))
        }) {
            return;
        }
        last.set(Some((count, now)));
        publish.borrow_mut()(ExtractionProgress {
            completed_entries: count as u64,
            ..checking()
        });
    };
    prepare_plan(
        snapshot,
        selection,
        limits,
        cancel,
        started,
        Layout {
            checked: Some(&checked),
            ..layout
        },
    )
}

fn checking() -> ExtractionProgress {
    ExtractionProgress {
        phase: ExtractionPhase::Checking,
        completed_entries: 0,
        total_entries: 0,
        bytes_written: 0,
        total_bytes: 0,
        current_entry: None,
    }
}

/// What a read of the members keeps its work for: this extraction.
fn spool_target<'a>(destination: &'a Path, options: &ExtractionOptions) -> spool::Target<'a> {
    spool::Target {
        destination,
        placement: options.placement,
        reads_members: options.apple_double == AppleDoubleChoice::Apply,
    }
}

/// The entries that the destination's existing items leave out.
fn skipped_entries(items: &[PreviewItem]) -> HashSet<EntryId> {
    items
        .iter()
        .filter(|item| matches!(item.action, OutputAction::Skip { .. }))
        .filter_map(|item| item.entry_id)
        .collect()
}

/// Whether the held password can open what `plan` reads first. A skipped
/// file is not read, so its data and its password do not matter.
fn check_password(
    snapshot: &ArchiveSnapshot,
    plan: &ExtractionPlan,
    skipped: &HashSet<EntryId>,
    options: &ExtractionOptions,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    if !options.check_password {
        return Ok(());
    }
    let read: Vec<EntryId> = plan
        .entries
        .iter()
        .map(|entry| entry.entry_id)
        .filter(|id| !skipped.contains(id))
        .collect();
    snapshot.check_held_password(&read, limits, cancel)
}

/// Extract `selection`, whose members are read. `spool` is the read when
/// it kept its work; `unread_metadata` warns about members that could not
/// be read.
#[allow(clippy::too_many_arguments)]
fn extract_selected<'s>(
    snapshot: &'s ArchiveSnapshot,
    selection: &ExtractionSelection,
    (destination, promised): (&Path, Option<(PromisedRoot<'_>, ExistingRoot)>),
    options: &ExtractionOptions,
    (limits, cancel, started): (&ExtractionLimits, &CancellationToken, Instant),
    progress: &mut dyn FnMut(ExtractionProgress),
    unread_metadata: Vec<String>,
    spool: Option<spool::Spool<'s>>,
    #[cfg(test)] hook: Option<TestHook<'_>>,
) -> Result<ExtractionReport, ArchiveError> {
    let layout = Layout::at(destination, options);
    #[cfg(target_os = "macos")]
    let mut plan = counted_plan(
        snapshot, selection, limits, cancel, started, layout, progress,
    )?;
    #[cfg(not(target_os = "macos"))]
    let mut plan = prepare_plan(snapshot, selection, limits, cancel, started, layout)?;
    #[cfg(target_os = "macos")]
    let mut reviewed_replacement = None;
    let promised_existing = if let Some((root, existing)) = promised {
        promise_paths(snapshot, &mut plan, &root, (limits, cancel, started))?;
        #[cfg(target_os = "macos")]
        {
            reviewed_replacement = root.replacement;
        }
        Some(existing)
    } else {
        None
    };
    let pin_promised_directories = promised_existing.is_some();
    let place = (options, pin_promised_directories);
    let settled = settle_names(&mut plan, snapshot, destination, place, || {
        check_job(started, limits, cancel)
    })?;
    let options = &*settled;
    // A link whose file is left out is read where that file is.
    let places = links::read_places(&plan.entries, snapshot);
    if options.preserve_metadata {
        // Complete each subtree before setting its directory metadata. The
        // open directory handles are then bounded by the existing depth limit.
        subtree_order(&mut plan.entries, &places);
    } else if !places.is_empty() {
        plan.entries.sort_by_key(|entry| {
            (
                places
                    .get(&entry.entry_id)
                    .copied()
                    .unwrap_or(entry.entry_id),
                entry.entry_id,
            )
        });
    }
    let new_target = match options.placement {
        Placement::NewDirectory => Some(DestinationParent::open(
            destination,
            "choose a new directory under an existing parent",
        )?),
        Placement::ExistingDirectory => None,
    };
    let existing = match options.placement {
        Placement::ExistingDirectory => Some(match promised_existing {
            Some(root) => root,
            None => ExistingRoot::open(destination)?,
        }),
        Placement::NewDirectory => None,
    };
    // A changed archive fails before destination creation, even for an empty ZIP.
    // Planning and destination validation already consumed part of this job's
    // deadline. Do not give a single long entry a second full timeout window.
    let mut stream_limits = limits.stream.clone();
    if stream_limits.operation_timeout != std::time::Duration::MAX {
        stream_limits.operation_timeout = stream_limits
            .operation_timeout
            .saturating_sub(started.elapsed());
    }
    // Staged files go into place by rename. Where one would be copied,
    // which needs room for it twice, the read is let go with its stage,
    // and the extraction decodes from the start, as it did before.
    #[cfg(any(unix, windows))]
    let spool = spool.filter(|spool| match (&new_target, &existing) {
        (Some(target), _) => spool.moves_all(&target.parent, false, &plan.entries),
        (None, Some(existing)) => spool.moves_all(&existing.dir, true, &plan.entries),
        (None, None) => false,
    });
    let (mut stream, staging) = match spool {
        Some(spool) => {
            let (stream, staging) = spool.resume(snapshot, &stream_limits, cancel)?;
            (stream, Some(staging))
        }
        None => (begin_stream(snapshot, &stream_limits, cancel)?, None),
    };
    stream.preflight_entries(
        &mut plan
            .entries
            .iter()
            .map(|entry| entry.entry_id)
            .chain(apple_double::AppleDoubles::reads(&plan)),
    )?;
    // What the extraction does not read leaves the stage now. The rest is
    // on the destination's volume already, where a move places it.
    if let Some(staging) = &staging {
        let read: HashSet<EntryId> = plan
            .entries
            .iter()
            .map(|entry| entry.entry_id)
            .chain(apple_double::AppleDoubles::reads(&plan))
            .collect();
        staging.keep_only(|id| read.contains(&id));
    }
    // A staged link is read, not moved.
    let staged_bytes = |skipped: &HashSet<EntryId>| {
        staging.as_ref().map_or(0, |staging| {
            staging.bytes_of(
                plan.entries
                    .iter()
                    .filter(|entry| entry.kind == EntryKind::File)
                    .map(|entry| entry.entry_id)
                    .filter(|id| !skipped.contains(id)),
            )
        })
    };
    let (mark, left_out) =
        extraction_mark(stream.download_mark(), options.leave_out_download_mark)?;
    let mut marker = Marker {
        mark: mark.as_ref(),
        not_stored: false,
    };
    check_job(started, limits, cancel)?;
    #[cfg(test)]
    if let Some(hook) = hook {
        hook(TestStage::ParentOpened)?;
    }
    let root = if let Some(target) = new_target {
        target.verify_parent()?;
        require_absent_extraction_target(&target)?;
        let holes = holes::kept_in(&target.parent);
        let needed = (plan.entries.iter()).fold(0_u64, |total, entry| {
            total.saturating_add(holes::room(snapshot, entry.entry_id, entry.size, holes))
        });
        free_space::check_needed(
            free_space::volume_space(&target.parent),
            needed.saturating_sub(staged_bytes(&HashSet::new())),
        )?;
        check_password(
            snapshot,
            &plan,
            &HashSet::new(),
            options,
            &stream_limits,
            cancel,
        )?;
        create_extraction_root(&target, options)?;
        Root::New(target)
    } else {
        let existing = existing.expect("an existing destination for this placement");
        let source = ProtectedInputs::new(snapshot)?;
        // Execution warns about stages again where it needs them.
        let walk = preflight(
            &plan,
            (&existing.dir, Some(&source)),
            options,
            snapshot,
            (limits, cancel, started),
            &StageHomes::new(&existing.path),
        )?;
        if walk.blocked > 0 {
            let paths = walk
                .items
                .iter()
                .filter(|item| matches!(item.action, OutputAction::Blocked { .. }))
                .take(NAMED_CONFLICTS)
                .map(|item| item.path.clone())
                .collect();
            return Err(conflict_error(walk.blocked, paths));
        }
        // Skipped files are not written; replaced ones need their full size
        // until the old copy is renamed away.
        let skipped = skipped_entries(&walk.items);
        let holes = holes::kept_in(&existing.dir);
        let needed = plan
            .entries
            .iter()
            .filter(|entry| !skipped.contains(&entry.entry_id))
            .fold(0_u64, |total, entry| {
                total.saturating_add(holes::room(snapshot, entry.entry_id, entry.size, holes))
            });
        // A staged file that is skipped frees its space now.
        if let Some(staging) = &staging {
            staging.keep_only(|id| !skipped.contains(&id));
        }
        free_space::check_needed(
            free_space::volume_space(&existing.dir),
            needed.saturating_sub(staged_bytes(&skipped)),
        )?;
        check_password(snapshot, &plan, &skipped, options, &stream_limits, cancel)?;
        existing.verify()?;
        Root::Existing(existing)
    };
    // From here on every outcome is a report: a new directory exists, or the
    // existing one may be written to.
    let display_root = root.path().to_owned();
    let mut report = ExtractionReport {
        destination: display_root.to_string_lossy().into_owned(),
        destination_created: matches!(root, Root::New(_)),
        status: ExtractionStatus::Completed,
        entries_planned: plan.entries.len() as u64,
        completed_entries: Vec::new(),
        files_written: 0,
        links_created: 0,
        directories_created: 0,
        directories_merged: 0,
        replaced: Vec::new(),
        kept_both: Vec::new(),
        changed_names: Vec::new(),
        relative_paths: 0,
        guessed_names: Vec::new(),
        relative_links: 0,
        outputs: Vec::new(),
        #[cfg(target_os = "macos")]
        retained: options.remember_files.then(super::RetainedOutputs::default),
        skipped: plan.skipped.clone(),
        damage: None,
        archive_damage: None,
        contents_in_doubt: false,
        bytes_written: 0,
        crc32_verified: false,
        incomplete: None,
        error: None,
        download_mark: DownloadMarkOutcome::Absent,
        metadata: options
            .preserve_metadata
            .then(ExtractionMetadataReport::default),
        metadata_policy: options.metadata_policy(snapshot),
        warnings: extraction_notes(snapshot, &plan, limits)
            .chain(unread_metadata)
            .collect(),
        apple_double: Vec::new(),
    };
    let mut apple = apple_double::AppleDoubles::new(&plan, matches!(root, Root::New(_)));
    let mut damaged = damaged::Damaged::default();
    let mut placer = Placer::new(
        &plan,
        options,
        snapshot,
        match &root {
            Root::Existing(_) => Some(ProtectedInputs::new(snapshot)?),
            Root::New(_) => None,
        },
        StageHomes::new(&display_root),
        pin_promised_directories,
    );
    #[cfg(target_os = "macos")]
    {
        placer.reviewed_replacement = reviewed_replacement;
    }
    let mut identity = None;
    let operation = (|| -> Result<(), ArchiveError> {
        let root_dir = root.open(&mut identity)?;
        if matches!(root, Root::New(_)) {
            marker.directory(&root_dir)?;
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
            if options.preserve_metadata && !pin_promised_directories {
                placer.homes.new_tree(&root_dir);
            }
        }
        let volume = Volume::of(&root_dir, &display_root);
        let mut pending_directories = Vec::new();
        #[cfg(test)]
        if let Some(hook) = hook {
            hook(TestStage::DestinationOpened)?;
        }
        let verify_root = || -> Result<(), ArchiveError> {
            check_job(started, limits, cancel)?;
            root.verify(identity.as_ref())
        };
        let (crc32_verified, waiting) = {
            let mut output = Output {
                plan: &plan,
                snapshot,
                options,
                limits,
                cancel,
                started,
                display_root: &display_root,
                root: &root_dir,
                report: &mut report,
                placer: &mut placer,
                marker: &mut marker,
                apple: &mut apple,
                damaged: &mut damaged,
                progress: &mut *progress,
                crc32_verified: true,
                local_bytes: 0,
                link_bytes: 0,
                links: links::Links::new(&plan, snapshot),
                volume,
                staging: staging.clone(),
                #[cfg(test)]
                hook,
            };
            for (sequence, entry) in plan.entries.iter().enumerate() {
                output.check()?;
                if matches!(options.placement, Placement::NewDirectory)
                    && plan.entries.len() >= 128
                    && let Some(next) = plan
                        .entries
                        .get(sequence + super::registry::STREAM_LOOKAHEAD)
                    && next.kind == EntryKind::File
                {
                    stream.prepare_entry(next.entry_id);
                }
                // The macOS metadata stored before this entry's data.
                let place = places
                    .get(&entry.entry_id)
                    .copied()
                    .unwrap_or(entry.entry_id);
                output.read_apple_double(&mut *stream, Some(place))?;
                output.leave_directories(
                    &mut *stream,
                    &mut pending_directories,
                    &entry.path,
                    &verify_root,
                )?;
                output.placer.keep_promised_ancestors(&entry.path);
                #[cfg(test)]
                if let Some(hook) = hook {
                    hook(TestStage::BeforeEntry(entry.entry_id))?;
                }
                output.publish(Some(entry.entry_id));
                output.check()?;
                root.verify(identity.as_ref())?;
                let anchored = pending_directories.last();
                let archived = entry_by_id(snapshot, entry.entry_id)?;
                if entry.kind == EntryKind::Directory {
                    if let Some((actual, directory, metadata)) =
                        output.write_directory(&mut *stream, entry, anchored)?
                    {
                        pending_directories.push(PendingDirectory {
                            planned: &entry.path,
                            actual,
                            #[cfg(unix)]
                            identity: links::Identity::from_metadata(&directory.dir_metadata()?),
                            directory,
                            metadata,
                        });
                    }
                    continue;
                }
                // Links, and hard links and copies of files this extraction
                // writes, come after the regular files.
                if output.links.defers(archived) {
                    output.defer(&mut *stream, entry, anchored, sequence)?;
                    continue;
                }
                let written = output.write_file(&mut *stream, entry, anchored, FileData::Stream)?;
                output.links.finish(entry.entry_id);
                if written && let Some(EntryLink::HardLink { source }) = &archived.link {
                    let source = entry_by_id(snapshot, *source)?;
                    output.report.warnings.push(format!(
                        "Wrote {:?} as a copy of {:?}, not as a hard link: this extraction did not write that file.",
                        entry.path, source.name.display
                    ));
                }
            }
            output.check()?;
            output.read_apple_double(&mut *stream, None)?;
            output.write_remaining_links(&mut *stream, &pending_directories)?;
            (
                output.crc32_verified,
                std::mem::take(&mut output.links.waiting),
            )
        };
        check_job(started, limits, cancel)?;
        publish_progress(progress, &plan, &report, ExtractionPhase::Finalizing, None);
        damaged.end(stream.finish())?;
        root.verify(identity.as_ref())?;
        finish_directory_metadata(
            &mut pending_directories,
            &root_dir,
            None,
            &mut report,
            || check_job(started, limits, cancel),
        )?;
        // Folders that waited for a hard link or copy inside them.
        let mut waiting = waiting;
        finish_directory_metadata(&mut waiting, &root_dir, None, &mut report, || {
            check_job(started, limits, cancel)
        })?;
        // A folder comes before those in it, which need the access to it.
        #[cfg(unix)]
        while let Some(folder) = placer.unfinished.pop() {
            check_job(started, limits, cancel)?;
            folder.finish(&root_dir);
        }
        report.crc32_verified = crc32_verified;
        Ok(())
    })();
    let operation = damaged.finish(operation, &mut report);
    report.warnings.extend(placer.homes.take_warnings());
    if let Some(staging) = &staging {
        staging.close(&mut report.warnings);
    }
    report.apple_double = apple.finish(&plan, &report, &placer.renumbered);
    report.changed_names = written_names(snapshot, &plan, &report, &placer);
    if left_out {
        report.download_mark = DownloadMarkOutcome::LeftOut;
    } else if mark.is_some() {
        report.download_mark = if marker.not_stored {
            report.warnings.push(EXTRACTED_MARK_NOT_KEPT.into());
            DownloadMarkOutcome::NotStored
        } else {
            DownloadMarkOutcome::Kept
        };
    }
    // Every listed entry was extracted, and the archive is damaged after
    // them: a TAR extracted as it is read says the same. Files that can be
    // wrong are named for any selection.
    let doubt = snapshot.session.contents_in_doubt();
    if operation.is_ok() {
        report
            .warnings
            .extend(snapshot.session.found_while_reading());
    }
    if operation.is_ok() && (doubt || options.may_lack_entries(snapshot, selection)) {
        report.archive_damage = snapshot.session.extraction_damage();
        report.contents_in_doubt = doubt;
        report.warnings.extend(report.archive_damage.clone());
    }
    if let Err(error) = operation.map_err(|error| snapshot.or_changed(error)) {
        report.status = if error == ArchiveError::Cancelled {
            ExtractionStatus::Cancelled
        } else {
            ExtractionStatus::Failed
        };
        report.error = Some(error);
    }
    #[cfg(target_os = "macos")]
    report.finish_selection();
    Ok(report)
}

/// The parent may still be readable after losing write access. Only
/// this first creation failure can safely offer a fresh destination.
fn create_extraction_root(
    target: &DestinationParent,
    options: &ExtractionOptions,
) -> Result<(), ArchiveError> {
    let builder = directory_builder(Usual::of(None, true, options).to_create());
    target
        .parent
        .create_dir_with(&target.leaf, &builder)
        .map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                target.exists_error()
            } else {
                super::destination::extraction_folder_error(error)
            }
        })
}

/// The paths where the outputs of an extraction went that did not get those
/// of the plan, by what had these paths.
fn renamed_outputs<'r>(
    report: &'r ExtractionReport,
    renumbered: &'r [RenamedOutput],
) -> HashMap<&'r str, &'r str> {
    report
        .kept_both
        .iter()
        .chain(renumbered)
        .map(|output| (&*output.path, &*output.written))
        .collect()
}

/// The outputs that were written under other names than the archive's, where
/// they are: those of `plan`, and those whose names something else got while
/// the extraction ran.
fn written_names(
    snapshot: &ArchiveSnapshot,
    plan: &ExtractionPlan,
    report: &ExtractionReport,
    placer: &Placer<'_>,
) -> Vec<ChangedName> {
    if plan.changed_names.is_empty() && placer.renumbered.is_empty() {
        return Vec::new();
    }
    let outputs: HashSet<&str> = report.outputs.iter().map(String::as_str).collect();
    let folders: HashSet<&str> = placer
        .folders
        .values()
        .flatten()
        .map(String::as_str)
        .collect();
    let renamed = renamed_outputs(report, &placer.renumbered);
    let planned = plan.changed_names.iter().filter_map(|name| {
        let written = written_path(&name.written, &renamed);
        let exists = if name.directory { &folders } else { &outputs };
        exists.contains(&*written).then(|| ChangedName {
            written,
            ..name.clone()
        })
    });
    let mut changed: Vec<ChangedName> = planned.collect();
    let listed: HashSet<String> = changed.iter().map(|name| name.written.clone()).collect();
    let others = placer
        .renumbered
        .iter()
        .filter(|output| !listed.contains(&output.written))
        .map(|output| {
            let entry = output.entry_id.and_then(|id| snapshot.entry(id));
            ChangedName {
                entry_id: output.entry_id,
                path: entry.map_or_else(|| output.path.clone(), |entry| entry_path(entry).into()),
                written: output.written.clone(),
                directory: folders.contains(&*output.written),
                problem: NameProblem::Taken,
            }
        });
    changed.extend(others);
    changed
}

/// What the outputs of one extraction share while it writes them.
struct Output<'j, 'p> {
    plan: &'p ExtractionPlan,
    snapshot: &'p ArchiveSnapshot,
    options: &'p ExtractionOptions,
    limits: &'j ExtractionLimits,
    cancel: &'j CancellationToken,
    started: Instant,
    display_root: &'j Path,
    root: &'j Dir,
    report: &'j mut ExtractionReport,
    placer: &'j mut Placer<'p>,
    marker: &'j mut Marker<'p>,
    /// The AppleDouble members to apply, read as the archive stores them.
    apple: &'j mut apple_double::AppleDoubles<'p>,
    /// The entries left out because their data is damaged.
    damaged: &'j mut damaged::Damaged,
    progress: &'j mut dyn FnMut(ExtractionProgress),
    /// Every entry written so far was checked against a recorded checksum.
    crc32_verified: bool,
    /// Bytes copied from files this extraction wrote, which the stream
    /// does not count.
    local_bytes: u64,
    /// Link targets, AppleDouble members and the data of damaged files
    /// that the stream read, which it counts but no file holds.
    link_bytes: u64,
    links: links::Links<'p>,
    /// The destination's volume. On a network volume each file is flushed
    /// before it counts.
    volume: Volume,
    /// Files a read of the `._` members decoded and staged on its way.
    #[cfg_attr(not(any(unix, windows)), allow(dead_code))]
    staging: Option<std::rc::Rc<spool::Staging>>,
    #[cfg(test)]
    hook: Option<TestHook<'j>>,
}

/// Where a file's bytes come from.
enum FileData {
    /// The entry's data, from the archive.
    Stream,
    /// A file this extraction wrote, opened and checked: the source of a
    /// hard link or copy.
    Written {
        file: File,
        /// The size of the file that holds the data. A TAR records zero
        /// for a hard link.
        size: u64,
        /// The source's CRC32 was verified when it was written.
        verified: bool,
        /// The CRC32 the archive records for these bytes.
        crc32: Option<u32>,
    },
}

impl<'p> Output<'_, 'p> {
    fn check(&self) -> Result<(), ArchiveError> {
        check_job(self.started, self.limits, self.cancel)
    }

    fn publish(&mut self, current: Option<EntryId>) {
        publish_progress(
            self.progress,
            self.plan,
            self.report,
            ExtractionPhase::Extracting,
            current,
        );
    }

    /// Place a folder entry and read its record. Returns the folder this
    /// extraction created for it when its metadata is restored later.
    fn write_directory(
        &mut self,
        stream: &mut dyn EntryStream,
        entry: &PlannedExtractionEntry,
        anchored: Option<&PendingDirectory<'_>>,
    ) -> Result<Option<(String, Dir, ExtractionEntryMetadata)>, ArchiveError> {
        let archived = entry_by_id(self.snapshot, entry.entry_id)?;
        let restore = self
            .options
            .preserve_metadata
            .then(|| ExtractionEntryMetadata::from_entry(archived, self.options.access))
            .filter(|metadata| metadata.has_restorable_fields());
        let placed =
            self.placer
                .directory(self.root, &entry.path, anchored, self.report, self.marker)?;
        self.apple_double_folder(&entry.path, placed.as_deref());
        let mut pending = None;
        if let Some(actual) = placed {
            self.report.outputs.push(actual.clone());
            let (local, link) = (self.local_bytes, self.link_bytes);
            let mut update = |value: StreamProgress| {
                update_progress(self.progress, self.plan, self.report, value, (local, link))
            };
            let before = stream.totals().bytes_written;
            let verified = match stream.copy_entry(entry.entry_id, &mut io::sink(), &mut update) {
                Ok(read) => read.crc32_verified,
                // The folder stays, as files can be written into it.
                Err(error) if self.goes_on_after(stream, &error) => {
                    let id = entry.entry_id;
                    self.left_out(stream, (id, actual.clone()), before, &error);
                    false
                }
                Err(error) => return Err(error),
            };
            self.crc32_verified &= verified;
            if let Some((id, directory)) = self.placer.new_explicit_directory.take() {
                debug_assert_eq!(id, entry.entry_id);
                if let Some(metadata) = restore {
                    pending = Some((actual, directory, metadata));
                }
            }
        }
        self.report.completed_entries.push(entry.entry_id);
        self.publish(None);
        Ok(pending)
    }

    /// Write one file: place it with the choices for what exists, write its
    /// data, restore its metadata and report it. Returns whether it was
    /// written.
    fn write_file(
        &mut self,
        stream: &mut dyn EntryStream,
        entry: &PlannedExtractionEntry,
        anchored: Option<&PendingDirectory<'_>>,
        data: FileData,
    ) -> Result<bool, ArchiveError> {
        let archived = entry_by_id(self.snapshot, entry.entry_id)?;
        let restore = self
            .options
            .preserve_metadata
            .then(|| ExtractionEntryMetadata::from_entry(archived, self.options.access));
        let usual = Usual::of(Some(archived), false, self.options);
        // A hard link or copy may name this file: keep its identity.
        let track = self.links.is_source(entry.entry_id);
        let (parent, name) = split_path(&entry.path);
        let Some(parent_actual) =
            self.placer
                .directory(self.root, parent, anchored, self.report, self.marker)?
        else {
            self.report.skipped.push(SkippedOutput {
                entry_id: Some(entry.entry_id),
                path: entry.path.clone(),
                reason: SkipReason::InSkippedFolder,
            });
            self.report.completed_entries.push(entry.entry_id);
            self.apple
                .not_written(&entry.path, AppleDoubleSkip::NotWritten);
            return Ok(false);
        };
        let directory = self
            .placer
            .open_directory(self.root, &parent_actual, anchored)?;
        #[cfg(any(unix, windows))]
        if matches!(data, FileData::Stream)
            && let Some(staging) = self.staging.clone()
            && let Some(staged) = staging.take_movable(entry.entry_id, &directory)
            && let Some(written) = self.move_staged(
                entry,
                (&staging, staged),
                &directory,
                (&parent_actual, name),
                (restore, usual),
                track,
            )?
        {
            return Ok(written);
        }
        let time = archived.modified_time;
        #[cfg_attr(not(any(unix, windows)), allow(unused_mut))]
        let (mut file, mut written, how) = match self.placer.open_file(
            &directory,
            (&parent_actual, name, &entry.path),
            time,
            (track, usual.to_create()),
        )? {
            FileTarget::Skip(reason) => {
                self.report.skipped.push(SkippedOutput {
                    entry_id: Some(entry.entry_id),
                    path: join(&parent_actual, name),
                    reason,
                });
                self.report.completed_entries.push(entry.entry_id);
                self.apple
                    .not_written(&entry.path, AppleDoubleSkip::NotWritten);
                return Ok(false);
            }
            FileTarget::Write { file, name, how } => (file, name, how),
        };
        let on_disk = how.marked_path(&parent_actual, &written);
        #[cfg_attr(not(any(unix, windows)), allow(unused_mut))]
        let mut output_path = join(&parent_actual, &written);
        #[cfg(target_os = "macos")]
        let direct = matches!(how, WriteKind::New | WriteKind::KeepBoth);
        #[cfg(target_os = "macos")]
        let remembered = direct && self.report.remember_file(&output_path, &file);
        self.report.incomplete = Some(IncompleteExtractionEntry {
            entry_id: entry.entry_id,
            path: output_path.clone(),
            bytes_written: 0,
            replacing: matches!(how, WriteKind::Replace { .. }),
        });
        let mut applied_metadata: Option<AppliedMetadata> = None;
        let mut restored = Restored::default();
        let mut applied_apple_double = Vec::new();
        let before = stream.totals().bytes_written;
        let copied = (|| -> Result<bool, ArchiveError> {
            // Marked before any byte is written, so a payload never
            // exists without the mark when the destination can store it.
            self.marker
                .file(&file, self.display_root, on_disk.as_deref())?;
            // The file is in `directory`, so on its volume.
            let volume: &Dir = &directory;
            let has_holes = matches!(data, FileData::Stream)
                && (self.snapshot.session)
                    .room_without_holes(entry.entry_id)
                    .is_some()
                && holes::kept_in(volume);
            let shared = has_holes.then(|| file.try_clone()).transpose()?;
            let verified = {
                #[cfg(test)]
                let mut writer = TestWriter {
                    file: &mut file,
                    entry_id: entry.entry_id,
                    writes: 0,
                    hook: self.hook,
                };
                #[cfg(test)]
                let inner: &mut dyn io::Write = &mut writer;
                #[cfg(not(test))]
                let inner: &mut dyn io::Write = &mut file;
                let mut guard = SpaceGuard::new(inner, volume);
                match data {
                    FileData::Stream => {
                        let (local, link) = (self.local_bytes, self.link_bytes);
                        let mut update = |value: StreamProgress| {
                            update_progress(
                                self.progress,
                                self.plan,
                                self.report,
                                value,
                                (local, link),
                            );
                        };
                        if let Some(shared) = shared {
                            let mut sparse = holes::HoleWriter::new(&mut guard, shared);
                            let copied = stream.copy_sparse_entry(
                                entry.entry_id,
                                &mut sparse,
                                &mut update,
                            )?;
                            sparse.finish()?;
                            copied.crc32_verified
                        } else {
                            stream
                                .copy_entry(entry.entry_id, &mut guard, &mut update)?
                                .crc32_verified
                        }
                    }
                    FileData::Written {
                        file: mut source,
                        size,
                        verified,
                        crc32,
                    } => {
                        let sum = links::copy_written(&mut source, &mut guard, size, |bytes| {
                            check_job(self.started, self.limits, self.cancel)?;
                            self.local_bytes = self.local_bytes.saturating_add(bytes);
                            self.report.bytes_written =
                                self.report.bytes_written.saturating_add(bytes);
                            if let Some(incomplete) = &mut self.report.incomplete {
                                incomplete.bytes_written =
                                    incomplete.bytes_written.saturating_add(bytes);
                            }
                            publish_progress(
                                self.progress,
                                self.plan,
                                self.report,
                                ExtractionPhase::Extracting,
                                Some(entry.entry_id),
                            );
                            Ok(())
                        })?;
                        match crc32 {
                            // The written source changed since it was
                            // verified.
                            Some(expected) if expected != sum => {
                                return Err(ArchiveError::DestinationChanged);
                            }
                            Some(_) => true,
                            None => verified,
                        }
                    }
                }
            };
            // A network file system may report a write error, such as a
            // full quota or a lost connection, only when the file is
            // flushed or closed. There each file is flushed before it
            // counts, and before its times are set, so the error fails
            // this entry instead of leaving a verified CRC for data the
            // server never stored.
            if self.volume == Volume::Network {
                #[cfg(test)]
                if let Some(hook) = self.hook {
                    hook(TestStage::Flush(entry.entry_id))
                        .map_err(|error| flush_failed(&output_path, &error))?;
                }
                network_flush::flush(&file).map_err(|error| flush_failed(&output_path, &error))?;
            }
            // Before the mode is restored, which may make the file read-only,
            // and before a replacement is renamed into place.
            applied_apple_double = self.apple.apply_to_file(&entry.path, &file);
            if let Some(metadata) = restore {
                applied_metadata = Some(metadata.restore_file(&file, &output_path));
            } else {
                restored = usual.finish_file(&file);
            }
            // A replacement is flushed before it is renamed over the
            // existing file, so a crash cannot leave an empty file in
            // its place. A new file on a local disk is not: extraction
            // promises no crash durability for the tree, and a flush per
            // file (a full drive-cache flush on macOS) made a 2,841-file
            // archive take 11 s instead of under 1 s.
            if matches!(how, WriteKind::Replace { .. }) {
                crate::durable::sync_all(&file)?;
            }
            Ok(verified)
        })();
        let copied = match copied {
            Err(error) if self.goes_on_after(stream, &error) => {
                let place = (&*directory, &*written, output_path);
                self.leave_out_file(stream, entry, place, (file, how), before, error)?;
                #[cfg(target_os = "macos")]
                if remembered {
                    self.report.forget_unfinished_file();
                }
                return Ok(false);
            }
            copied => copied,
        };
        let verified = match how {
            #[cfg(any(unix, windows))]
            WriteKind::Whole { hidden } => {
                self.report.incomplete = None;
                let place = (&*directory, &*parent_actual, name);
                let Some((verified, other)) =
                    self.place_whole(entry, place, time, (&hidden, &file), copied)?
                else {
                    return Ok(false);
                };
                output_path = join(&parent_actual, &other);
                written = other;
                verified
            }
            WriteKind::Replace {
                stage,
                choice,
                time,
            } => {
                let replaced = copied.and_then(|verified| {
                    #[cfg(test)]
                    if let Some(hook) = self.hook {
                        hook(TestStage::BeforeReplace(entry.entry_id))?;
                    }
                    #[cfg(target_os = "macos")]
                    if let Some(reviewed) = &self.placer.reviewed_replacement {
                        // A stopped Finder extraction must leave the approved
                        // item in place even if its output already finished decoding.
                        reviewed.publish(
                            &directory,
                            name,
                            &stage,
                            &file,
                            (self.placer.snapshot, self.cancel),
                            &mut self.report.warnings,
                        )?;
                        return Ok((verified, ReplacementOutcome::Published));
                    }
                    let finished = finish_replace(
                        &directory,
                        (&stage, &file),
                        (name, &entry.path),
                        choice,
                        time,
                        self.placer.source.as_ref(),
                        self.placer.options,
                    )?;
                    Ok((verified, finished))
                });
                let skipped = match replaced {
                    Ok((verified, ReplacementOutcome::Published)) => {
                        finish_replacement_stage(
                            &stage,
                            &directory,
                            &file,
                            false,
                            &mut self.report.warnings,
                        );
                        self.report.replaced.push(ReplacedOutput {
                            entry_id: entry.entry_id,
                            path: join(&parent_actual, name),
                        });
                        Ok(verified)
                    }
                    Ok((_, ReplacementOutcome::Skipped(reason))) => Err(reason),
                    Ok((_, ReplacementOutcome::ChangedAfterRename)) => {
                        finish_replacement_stage(
                            &stage,
                            &directory,
                            &file,
                            false,
                            &mut self.report.warnings,
                        );
                        self.report.incomplete = None;
                        self.report.warnings.push(format!(
                            "Could not confirm the verified replacement at {output_path:?} after renaming it."
                        ));
                        return Err(ArchiveError::DestinationChanged);
                    }
                    Err(error) => {
                        finish_replacement_stage(
                            &stage,
                            &directory,
                            &file,
                            true,
                            &mut self.report.warnings,
                        );
                        return Err(error);
                    }
                };
                match skipped {
                    Ok(verified) => verified,
                    Err(reason) => {
                        // The existing file changed during the copy and is
                        // now as new as the archive's: keep it.
                        finish_replacement_stage(
                            &stage,
                            &directory,
                            &file,
                            true,
                            &mut self.report.warnings,
                        );
                        self.report.skipped.push(SkippedOutput {
                            entry_id: Some(entry.entry_id),
                            path: join(&parent_actual, name),
                            reason,
                        });
                        self.report.completed_entries.push(entry.entry_id);
                        self.report.incomplete = None;
                        self.apple
                            .not_written(&entry.path, AppleDoubleSkip::NotWritten);
                        self.publish(None);
                        return Ok(false);
                    }
                }
            }
            WriteKind::KeepBoth => {
                let verified = copied?;
                let place = (&*parent_actual, name);
                self.placer.renamed(self.report, entry, place, &output_path);
                verified
            }
            WriteKind::New => copied?,
        };
        #[cfg(target_os = "macos")]
        if !direct {
            self.report.remember_file(&output_path, &file);
        }
        self.crc32_verified &= verified;
        if let Some(applied) = applied_metadata {
            restored = applied.restored();
            applied.report(self.report);
        }
        self.apple.file_written(
            &entry.path,
            &output_path,
            (&file, restored),
            applied_apple_double,
            &mut self.report.warnings,
        );
        if track
            && let Err(error) =
                self.links
                    .record(entry.entry_id, &parent_actual, &written, &file, verified)
        {
            // Some volumes have no file IDs. The hard links and copies of
            // this file are then decoded from the archive.
            self.report.warnings.push(format!(
                "Could not identify {:?} after writing it ({error}), so its hard links and copies are written from the archive.",
                join(&parent_actual, &written)
            ));
        }
        self.damaged.read |= entry.size > 0;
        self.report.files_written += 1;
        self.report.outputs.push(output_path);
        self.report.completed_entries.push(entry.entry_id);
        self.report.incomplete = None;
        self.publish(None);
        Ok(true)
    }
}

impl Output<'_, '_> {
    /// Write a file the read of the `._` members staged, by moving it into
    /// place with the choices for what exists, as [`Self::write_file`]
    /// writes one from the archive. Returns whether it was written, or
    /// `None` when the folder cannot take a rename from the stage: the
    /// staged file is then back in the stage, and is copied as the stream
    /// serves it.
    #[cfg(any(unix, windows))]
    fn move_staged(
        &mut self,
        entry: &PlannedExtractionEntry,
        (staging, staged): (&spool::Staging, spool::Staged),
        directory: &Dir,
        (parent_actual, name): (&str, &str),
        (restore, usual): (Option<ExtractionEntryMetadata>, Usual),
        track: bool,
    ) -> Result<Option<bool>, ArchiveError> {
        let time = entry_by_id(self.snapshot, entry.entry_id)?.modified_time;
        let verified = staged.verified;
        let mut applied_metadata = None;
        let mut restored = Restored::default();
        let mut applied_apple_double = Vec::new();
        let mut taken_apple_double = Vec::new();
        let moved = (|| -> Result<Moved, ArchiveError> {
            let file = &staged.file;
            let planned_path = join(parent_actual, name);
            // As a file written in place: marked, with its metadata and the
            // folder's inherited ACL, before anyone can see it. Windows
            // marks a file through its path.
            #[cfg(unix)]
            self.marker.file(file, self.display_root, None)?;
            #[cfg(windows)]
            self.marker.file(file, staging.path(), Some(&staged.name))?;
            if self.volume == Volume::Network {
                network_flush::flush(file).map_err(|error| flush_failed(&planned_path, &error))?;
            }
            (applied_apple_double, taken_apple_double) =
                self.apple.apply_to_staged(&entry.path, file);
            // It was made in a private folder, with access for its owner.
            #[cfg(unix)]
            usual.open_up(file)?;
            if let Some(metadata) = restore {
                applied_metadata = Some(metadata.restore_file(file, &planned_path));
            } else {
                restored = usual.finish_file(file);
            }
            #[cfg(target_os = "macos")]
            if let Some(acl) = arcforge_platform_fs::inherited_acl(directory, false)? {
                acl.apply(file)?;
            }
            self.placer.move_file(
                directory,
                (parent_actual, name),
                &entry.path,
                time,
                (staging.dir(), &staged.name, file),
            )
        })();
        let moved = match moved {
            Ok(Moved::Elsewhere) => {
                // Nothing is visible yet. What was set on the staged file
                // is set again on the copy.
                self.apple.put_back(&entry.path, taken_apple_double);
                staging.put_back(entry.entry_id, staged);
                return Ok(None);
            }
            Ok(moved) => moved,
            Err(error) => {
                staging.discard(staged);
                return Err(error);
            }
        };
        let Some(written) = self.record_move(entry, (parent_actual, name), moved)? else {
            staging.discard(staged);
            return Ok(Some(false));
        };
        self.placer.made_file(&staged.file);
        let output_path = join(parent_actual, &written);
        self.crc32_verified &= verified;
        if let Some(applied) = applied_metadata {
            restored = applied.restored();
            applied.report(self.report);
        }
        self.apple.file_written(
            &entry.path,
            &output_path,
            (&staged.file, restored),
            applied_apple_double,
            &mut self.report.warnings,
        );
        if track
            && let Err(error) = self.links.record(
                entry.entry_id,
                parent_actual,
                &written,
                &staged.file,
                verified,
            )
        {
            self.report.warnings.push(format!(
                "Could not identify {output_path:?} after writing it ({error}), so its hard links and copies are written from the archive."
            ));
        }
        // The stream does not count a file that is moved.
        self.local_bytes = self.local_bytes.saturating_add(staged.size);
        self.report.bytes_written = self.report.bytes_written.saturating_add(staged.size);
        #[cfg(target_os = "macos")]
        self.report.remember_file(&output_path, &staged.file);
        self.report.files_written += 1;
        self.report.outputs.push(output_path);
        self.report.completed_entries.push(entry.entry_id);
        self.publish(None);
        Ok(Some(true))
    }

    /// Give the file `hidden`, which was written beside its name, that name,
    /// with the choices for what exists, or remove it when it is not complete.
    /// Returns whether its data is verified and the name that it got, or
    /// `None` when it was left out.
    #[cfg(any(unix, windows))]
    fn place_whole(
        &mut self,
        entry: &PlannedExtractionEntry,
        (directory, parent_actual, name): (&Dir, &str, &str),
        time: ModifiedTime,
        (hidden, file): (&str, &File),
        copied: Result<bool, ArchiveError>,
    ) -> Result<Option<(bool, String)>, ArchiveError> {
        let place = (parent_actual, name);
        let placed = copied.and_then(|verified| {
            let staged = (directory, hidden, file);
            let moved = self
                .placer
                .move_file(directory, place, &entry.path, time, staged)?;
            Ok((verified, moved))
        });
        if matches!(placed, Err(_) | Ok((_, Moved::Skip(_) | Moved::Elsewhere)))
            && let Err(error) = remove_temporary(directory, hidden, file)
        {
            self.report.warnings.push(format!(
                "Could not remove the unfinished file {:?}: {error}",
                join(parent_actual, hidden)
            ));
        }
        let (verified, moved) = placed?;
        let written = self.record_move(entry, place, moved)?;
        Ok(written.map(|written| (verified, written)))
    }

    /// Report where a complete file went. Returns the name that it got, or
    /// `None` when it was left out.
    #[cfg(any(unix, windows))]
    fn record_move(
        &mut self,
        entry: &PlannedExtractionEntry,
        (parent_actual, name): (&str, &str),
        moved: Moved,
    ) -> Result<Option<String>, ArchiveError> {
        let path = join(parent_actual, name);
        match moved {
            Moved::New => {}
            Moved::KeptBoth(written) => {
                let path = join(parent_actual, &written);
                self.placer
                    .renamed(self.report, entry, (parent_actual, name), &path);
                return Ok(Some(written));
            }
            Moved::Replaced => self.report.replaced.push(ReplacedOutput {
                entry_id: entry.entry_id,
                path,
            }),
            Moved::Skip(reason) => {
                self.report.skipped.push(SkippedOutput {
                    entry_id: Some(entry.entry_id),
                    path,
                    reason,
                });
                self.report.completed_entries.push(entry.entry_id);
                self.apple
                    .not_written(&entry.path, AppleDoubleSkip::NotWritten);
                self.publish(None);
                return Ok(None);
            }
            Moved::ChangedAfterRename => {
                self.report.warnings.push(format!(
                    "Could not confirm the verified replacement at {path:?} after renaming it."
                ));
                return Err(ArchiveError::DestinationChanged);
            }
            Moved::Elsewhere => return Err(ArchiveError::DestinationChanged),
        }
        Ok(Some(name.to_owned()))
    }
}

/// Where a staged file went.
#[cfg(any(unix, windows))]
enum Moved {
    New,
    KeptBoth(String),
    Replaced,
    Skip(SkipReason),
    ChangedAfterRename,
    /// Nowhere: the system refuses to rename it into the folder, as Linux
    /// does into a folder with another encryption policy or project quota.
    Elsewhere,
}

/// The error for a file whose flush failed on a network destination.
fn flush_failed(path: &str, error: &io::Error) -> ArchiveError {
    ArchiveError::Io(format!(
        "{path:?} could not be flushed to the network volume: {error}"
    ))
}

struct PendingDirectory<'a> {
    planned: &'a str,
    actual: String,
    directory: Dir,
    // The pinned handle keeps this inode alive. Check the current name
    // against it on every use, even for an immediate child.
    #[cfg(unix)]
    identity: links::Identity,
    metadata: ExtractionEntryMetadata,
}

impl PendingDirectory<'_> {
    fn verify(&self, root: &Dir) -> Result<(), ArchiveError> {
        let current =
            open_path(root, &self.actual).map_err(|_| ArchiveError::DestinationChanged)?;
        #[cfg(unix)]
        let same = links::Identity::from_metadata(&current.dir_metadata()?) == self.identity;
        #[cfg(not(unix))]
        let same = same_directory(&current, &self.directory)?;
        if !same {
            return Err(ArchiveError::DestinationChanged);
        }
        Ok(())
    }
}

/// A parent already pinned by the extraction can be used in place.
/// A deeper path needs its own handle for the duration of the write.
enum OutputDirectory<'a> {
    Borrowed(&'a Dir),
    Opened(Dir),
}

impl std::ops::Deref for OutputDirectory<'_> {
    type Target = Dir;

    fn deref(&self) -> &Dir {
        match self {
            Self::Borrowed(directory) => directory,
            Self::Opened(directory) => directory,
        }
    }
}

fn open_output_directory<'d>(
    root: &'d Dir,
    path: &str,
    anchored: Option<&'d PendingDirectory<'_>>,
) -> Result<OutputDirectory<'d>, ArchiveError> {
    let Some(parent) = anchored else {
        if path.is_empty() {
            return Ok(OutputDirectory::Borrowed(root));
        }
        return open_path(root, path).map(OutputDirectory::Opened);
    };
    parent.verify(root)?;
    let relative = match path.strip_prefix(&parent.actual) {
        Some("") => return Ok(OutputDirectory::Borrowed(&parent.directory)),
        Some(suffix) => suffix
            .strip_prefix('/')
            .ok_or(ArchiveError::DestinationChanged)?,
        None => return Err(ArchiveError::DestinationChanged),
    };
    open_path(&parent.directory, relative).map(OutputDirectory::Opened)
}

/// Order `entries` so that each folder's contents come together, right after
/// the folder. Siblings keep archive order, by the first entry other than a
/// folder each one holds: a solid archive is then read in one pass wherever
/// its layout allows, instead of from its start for each entry that comes
/// earlier in path order than in the archive. A folder entry has no data to
/// read, and tar on macOS lists a folder's subfolders well before their
/// contents, so a folder's own entry places only a subtree of folders. An
/// entry in `places` counts as being where the entry it reads is.
fn subtree_order(entries: &mut [PlannedExtractionEntry], places: &HashMap<EntryId, EntryId>) {
    let place = |entry: &PlannedExtractionEntry| {
        places
            .get(&entry.entry_id)
            .copied()
            .unwrap_or(entry.entry_id)
    };
    fn ends(path: &str) -> impl Iterator<Item = usize> + '_ {
        path.match_indices('/')
            .map(|(at, _)| at)
            .chain(std::iter::once(path.len()))
    }
    let mut first_data: HashMap<&str, EntryId> = HashMap::new();
    let mut first_folder: HashMap<&str, EntryId> = HashMap::new();
    for entry in entries.iter() {
        let at = place(entry);
        let first = if entry.kind == EntryKind::Directory {
            &mut first_folder
        } else {
            &mut first_data
        };
        for end in ends(&entry.path) {
            first
                .entry(&entry.path[..end])
                .and_modify(|id| *id = (*id).min(at))
                .or_insert(at);
        }
    }
    let keys: HashMap<EntryId, Vec<EntryId>> = entries
        .iter()
        .map(|entry| {
            let key = ends(&entry.path)
                .map(|end| {
                    let prefix = &entry.path[..end];
                    first_data
                        .get(prefix)
                        .or_else(|| first_folder.get(prefix))
                        .copied()
                        .expect("every prefix of a planned path is recorded")
                })
                .collect();
            (entry.entry_id, key)
        })
        .collect();
    entries.sort_by(|left, right| {
        keys[&left.entry_id]
            .cmp(&keys[&right.entry_id])
            .then(place(left).cmp(&place(right)))
            .then(left.entry_id.cmp(&right.entry_id))
    });
}

fn finish_directory_metadata(
    pending: &mut Vec<PendingDirectory<'_>>,
    root: &Dir,
    next_path: Option<&str>,
    report: &mut ExtractionReport,
    check_job: impl Fn() -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    while let Some(folder) = pending.last() {
        if next_path
            .and_then(|path| path.strip_prefix(folder.planned))
            .is_some_and(|suffix| suffix.starts_with('/'))
        {
            break;
        }
        check_job()?;
        folder.verify(root)?;
        folder
            .metadata
            .restore_directory(&folder.directory, &folder.actual)
            .report(report);
        pending.pop();
    }
    Ok(())
}

/// Places folders and files as the extraction writes, deciding again for
/// every path that exists: the destination may have changed since the
/// preview.
struct Placer<'a> {
    options: &'a ExtractionOptions,
    snapshot: &'a ArchiveSnapshot,
    /// The source archive's identity when writing into an existing folder.
    source: Option<ProtectedInputs>,
    /// Explicit folder entries by output path.
    owners: HashMap<&'a str, EntryId>,
    /// What the destination does with names.
    rules: NameRules,
    /// The planned paths whose last name is not the one in the archive.
    new_names: HashSet<&'a str>,
    /// Whether every output gets a number when its name is taken: in a new
    /// folder nothing is there that the user could choose about.
    numbers_all: bool,
    /// What the disk has by the names of the outputs, when the destination
    /// existed before.
    disk: DiskNames,
    /// The planned paths whose names the disk has for another item: no
    /// earlier copy of the output, but one with another name, or an output of
    /// this extraction.
    taken: HashSet<String>,
    /// The numbers given so far.
    numbers: Numbers,
    /// The outputs that got a number because something has their name.
    renumbered: Vec<RenamedOutput>,
    /// Keys of every planned path and of every Keep Both name.
    reserved: HashSet<String>,
    /// Folders already placed: the actual path, or `None` when skipped.
    folders: HashMap<String, Option<String>>,
    /// The planned paths of the folders this extraction created.
    created: HashSet<String>,
    /// The handle obtained when the current explicit folder was created.
    new_explicit_directory: Option<(EntryId, Dir)>,
    /// The folders of this extraction that get their time, or lose the access
    /// that the archive does not give, after everything in them.
    #[cfg(unix)]
    unfinished: Vec<UnfinishedFolder>,
    /// Live handles for a native promise's current directory and its parents.
    promised_directories: Option<HashMap<String, Handle>>,
    /// The one existing file explicitly approved for a Finder replacement.
    #[cfg(target_os = "macos")]
    reviewed_replacement: Option<promise_replace::ReviewedFile>,
    /// Where stages go when a destination folder cannot hold them.
    homes: std::rc::Rc<StageHomes>,
}

/// A folder that this extraction made and that waits for its contents.
#[cfg(unix)]
struct UnfinishedFolder {
    path: String,
    identity: links::Identity,
    usual: Usual,
}

#[cfg(unix)]
impl UnfinishedFolder {
    /// Leave alone what has its name if that is another folder now.
    fn finish(&self, root: &Dir) {
        if let Ok(directory) = open_path(root, &self.path)
            && let Ok(metadata) = directory.dir_metadata()
            && links::Identity::from_metadata(&metadata) == self.identity
        {
            self.usual.finish_directory(&directory);
        }
    }
}

enum FileTarget {
    Skip(SkipReason),
    Write {
        file: File,
        /// The name written, or for a replacement the name it replaces.
        name: String,
        how: WriteKind,
    },
}

enum WriteKind {
    New,
    KeepBoth,
    /// Written to a stage on the same filesystem, then renamed over the name.
    Replace {
        stage: ReplacementStage,
        /// The choice and archive time that chose Replace, decided again
        /// just before the rename.
        choice: ConflictChoice,
        time: ModifiedTime,
    },
    /// Written beside its name, which it gets when it is complete.
    #[cfg(any(unix, windows))]
    Whole {
        hidden: String,
    },
}

impl WriteKind {
    /// The path below the extraction root of the file being written, for a
    /// mark that is set by path, or `None` when the file is outside the
    /// destination: a Unix replacement is staged in a protected folder
    /// elsewhere, and its mark goes through the open file.
    fn marked_path(&self, parent: &str, written: &str) -> Option<String> {
        match self {
            Self::Replace { stage, .. } => stage.relative_path(parent),
            #[cfg(any(unix, windows))]
            Self::Whole { hidden } => Some(join(parent, hidden)),
            Self::New | Self::KeepBoth => Some(join(parent, written)),
        }
    }
}

impl<'a> Placer<'a> {
    fn new(
        plan: &'a ExtractionPlan,
        options: &'a ExtractionOptions,
        snapshot: &'a ArchiveSnapshot,
        source: Option<ProtectedInputs>,
        homes: StageHomes,
        pin_promised_directories: bool,
    ) -> Self {
        Self {
            options,
            snapshot,
            numbers_all: source.is_none() && options.names == NameChoice::Change,
            disk: DiskNames::default(),
            taken: HashSet::new(),
            numbers: plan.numbers.clone(),
            renumbered: Vec::new(),
            source,
            homes: std::rc::Rc::new(homes),
            owners: plan
                .outputs
                .iter()
                .filter(|node| node.directory)
                .filter_map(|node| Some((node.path.as_str(), node.entry?)))
                .collect(),
            rules: plan.rules,
            new_names: plan
                .outputs
                .iter()
                .filter(|node| node.new_name)
                .map(|node| &*node.path)
                .collect(),
            reserved: plan
                .outputs
                .iter()
                .map(|node| plan.rules.key(&node.path))
                .collect(),
            folders: HashMap::new(),
            created: HashSet::new(),
            new_explicit_directory: None,
            #[cfg(unix)]
            unfinished: Vec::new(),
            promised_directories: pin_promised_directories.then(HashMap::new),
            #[cfg(target_os = "macos")]
            reviewed_replacement: None,
        }
    }

    /// Whether the output `planned` gets the next number when something has
    /// its name, whatever the choice for what exists says.
    fn gets_number(&self, planned: &str, directory: bool) -> bool {
        self.numbers_all
            || (self.options.names == NameChoice::Change && self.taken.contains(planned))
            || (self.new_names.contains(planned)
                && self.options.choice(planned, directory) != ConflictChoice::Skip)
    }

    /// The choice for what exists at the path of the output `planned`.
    fn choice(&self, planned: &str, directory: bool) -> ConflictChoice {
        if self.gets_number(planned, directory) {
            return ConflictChoice::KeepBoth;
        }
        match self.options.choice(planned, directory) {
            choice @ (ConflictChoice::Skip | ConflictChoice::KeepBoth) => choice,
            // Nothing is replaced or merged that is no copy of the output.
            _ if self.taken.contains(planned) => ConflictChoice::Stop,
            choice => choice,
        }
    }

    /// Find out whether the item at `name` in `directory`, where the output
    /// `planned` goes, is another one than an earlier copy of the output.
    /// Returns whether that is new, so that the choice has to be asked again.
    fn meets_another(
        &mut self,
        directory: &Dir,
        (parent_actual, name, planned): (&str, &str, &str),
        is_directory: bool,
    ) -> bool {
        // The system chose the name of a promised item.
        let chosen = self.promised_directories.is_some() && parent_actual.is_empty();
        if self.source.is_none() || chosen || self.gets_number(planned, is_directory) {
            return false;
        }
        let skipped = self.options.choice(planned, is_directory) == ConflictChoice::Skip;
        (self.disk.has_made(directory, name)
            || (!skipped && self.disk.is_another(directory, parent_actual, name)))
            && self.taken.insert(planned.to_owned())
    }

    /// Remember that this extraction made the item `name` in `directory`.
    fn made_at(&mut self, directory: &Dir, name: &str) {
        if self.source.is_some() {
            self.disk.made_at(directory, name);
        }
    }

    /// Remember that this extraction made `file`.
    fn made_file(&mut self, file: &File) {
        if self.source.is_some() {
            self.disk.made_file(file);
        }
    }

    /// Report that `entry` was written to `written`, because something had
    /// its name in the folder `parent`.
    fn renamed(
        &mut self,
        report: &mut ExtractionReport,
        entry: &PlannedExtractionEntry,
        (parent, name): (&str, &str),
        written: &str,
    ) {
        let output = RenamedOutput {
            entry_id: Some(entry.entry_id),
            path: join(parent, name),
            written: written.to_owned(),
        };
        if self.gets_number(&entry.path, false) {
            self.renumbered.push(output);
        } else {
            report.kept_both.push(output);
        }
    }

    fn keep_promised_ancestors(&mut self, next_path: &str) {
        if let Some(promised) = &mut self.promised_directories {
            // Promises preserve metadata and therefore use subtree order. A
            // completed sibling subtree will not be reopened for later writes.
            promised.retain(|path, _| {
                next_path == path
                    || next_path
                        .strip_prefix(path)
                        .is_some_and(|suffix| suffix.starts_with('/'))
            });
        }
    }

    fn open_directory<'d>(
        &self,
        root: &'d Dir,
        path: &str,
        anchored: Option<&'d PendingDirectory<'_>>,
    ) -> Result<OutputDirectory<'d>, ArchiveError> {
        let Some(promised) = &self.promised_directories else {
            return open_output_directory(root, path, anchored);
        };
        let mut current = root.try_clone()?;
        let mut prefix = String::new();
        for name in path.split('/').filter(|name| !name.is_empty()) {
            prefix = join(&prefix, name);
            let expected = promised
                .get(&prefix)
                .ok_or(ArchiveError::DestinationChanged)?;
            current = open_search_directory(&current, name)
                .map_err(|_| ArchiveError::DestinationChanged)?;
            if !is_directory(&current, expected)? {
                return Err(ArchiveError::DestinationChanged);
            }
        }
        Ok(OutputDirectory::Opened(current))
    }

    /// The actual path of the planned folder, created or merged as needed,
    /// or `None` when it or a folder above it is skipped.
    fn directory(
        &mut self,
        root: &Dir,
        planned: &str,
        anchored: Option<&PendingDirectory<'_>>,
        report: &mut ExtractionReport,
        marker: &mut Marker<'_>,
    ) -> Result<Option<String>, ArchiveError> {
        if planned.is_empty() {
            return Ok(Some(String::new()));
        }
        if let Some(placed) = self.folders.get(planned) {
            return Ok(placed.clone());
        }
        let (parent, name) = split_path(planned);
        let entry_id = self.owners.get(planned).copied();
        let placed = match self.directory(root, parent, anchored, report, marker)? {
            None => {
                report.skipped.push(SkippedOutput {
                    entry_id,
                    path: planned.to_owned(),
                    reason: SkipReason::InSkippedFolder,
                });
                None
            }
            Some(parent_actual) => {
                let directory = self.open_directory(root, &parent_actual, anchored)?;
                self.place_directory(
                    &directory,
                    &parent_actual,
                    name,
                    planned,
                    entry_id,
                    report,
                    marker,
                )?
            }
        };
        self.folders.insert(planned.to_owned(), placed.clone());
        Ok(placed)
    }

    #[allow(clippy::too_many_arguments)]
    fn place_directory(
        &mut self,
        directory: &Dir,
        parent_actual: &str,
        name: &str,
        planned: &str,
        entry_id: Option<EntryId>,
        report: &mut ExtractionReport,
        marker: &mut Marker<'_>,
    ) -> Result<Option<String>, ArchiveError> {
        let restore = directory_needs_staging(self.options, self.snapshot, entry_id);
        let entry = entry_id.and_then(|id| self.snapshot.entry(id));
        let usual = Usual::of(entry, true, self.options);
        let mode = usual.to_create();
        let require_pin = self.promised_directories.is_some();
        let homes = std::rc::Rc::clone(&self.homes);
        for _ in 0..3 {
            let Some(existing) = probe(directory, name)? else {
                match create_output_directory(
                    directory,
                    (parent_actual, name),
                    (restore, require_pin, mode),
                    &homes,
                    &mut report.warnings,
                ) {
                    Ok(created) => {
                        report.directories_created += 1;
                        self.created.insert(planned.to_owned());
                        self.made_at(directory, name);
                        self.mark_created_directory(
                            directory,
                            (parent_actual, name),
                            (entry_id.filter(|_| restore), usual),
                            marker,
                            created,
                        )?;
                        return Ok(Some(join(parent_actual, name)));
                    }
                    // Created by someone else since the check: decide again.
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error.into()),
                }
            };
            self.meets_another(directory, (parent_actual, name, planned), true);
            let choice = self.choice(planned, true);
            return match self.options.decide_at(
                planned,
                choice,
                true,
                &existing,
                ModifiedTime::default(),
            ) {
                Decision::Merge => {
                    // Opening without following proves it is still a folder.
                    open_search_directory(directory, name)
                        .map_err(|_| ArchiveError::DestinationChanged)?;
                    report.directories_merged += 1;
                    Ok(Some(join(parent_actual, name)))
                }
                Decision::KeepBoth => {
                    let numbered = self.gets_number(planned, true);
                    let place = (parent_actual, name, planned);
                    let written = self.keep_both(place, true, |candidate| {
                        create_output_directory(
                            directory,
                            (parent_actual, candidate),
                            (restore, require_pin, mode),
                            &homes,
                            &mut report.warnings,
                        )
                    })?;
                    report.directories_created += 1;
                    self.created.insert(planned.to_owned());
                    self.made_at(directory, &written.0);
                    let actual = join(parent_actual, &written.0);
                    let renamed = if numbered {
                        &mut self.renumbered
                    } else {
                        &mut report.kept_both
                    };
                    renamed.push(RenamedOutput {
                        entry_id,
                        path: join(parent_actual, name),
                        written: actual.clone(),
                    });
                    self.mark_created_directory(
                        directory,
                        (parent_actual, &written.0),
                        (entry_id.filter(|_| restore), usual),
                        marker,
                        written.1,
                    )?;
                    Ok(Some(actual))
                }
                Decision::Skip(reason) => {
                    report.skipped.push(SkippedOutput {
                        entry_id,
                        path: join(parent_actual, name),
                        reason,
                    });
                    Ok(None)
                }
                Decision::Blocked(_) | Decision::Replace => {
                    Err(conflict_error(1, vec![planned.to_owned()]))
                }
            };
        }
        Err(ArchiveError::DestinationChanged)
    }

    fn mark_created_directory(
        &mut self,
        parent: &Dir,
        (_parent_path, name): (&str, &str),
        (_entry, usual): (Option<EntryId>, Usual),
        marker: &mut Marker<'_>,
        created: CreatedDirectory,
    ) -> Result<(), ArchiveError> {
        #[cfg(not(unix))]
        let _ = usual;
        match created {
            CreatedDirectory::Direct => {
                let directory = open_search_directory(parent, name)?;
                marker.directory(&directory)?;
                #[cfg(unix)]
                if usual.waits() && !self.options.preserve_metadata {
                    self.unfinished.push(UnfinishedFolder {
                        path: join(_parent_path, name),
                        identity: links::Identity::from_metadata(&directory.dir_metadata()?),
                        usual,
                    });
                }
            }
            #[cfg(any(
                target_os = "macos",
                target_os = "linux",
                target_os = "freebsd",
                windows
            ))]
            CreatedDirectory::Pinned(directory) => {
                marker.directory(&directory)?;
                #[cfg(unix)]
                if usual.waits() && !self.options.preserve_metadata {
                    self.unfinished.push(UnfinishedFolder {
                        path: join(_parent_path, name),
                        identity: links::Identity::from_metadata(&directory.dir_metadata()?),
                        usual,
                    });
                }
                if let Some(promised) = &mut self.promised_directories {
                    promised.insert(join(_parent_path, name), directory_identity(&directory)?);
                }
                if let Some(entry) = _entry {
                    debug_assert!(self.new_explicit_directory.is_none());
                    self.new_explicit_directory = Some((entry, directory));
                }
            }
            #[cfg(target_os = "macos")]
            CreatedDirectory::PublishedAclFailure(directory, error) => {
                if marker.directory(&directory).is_err() {
                    marker.not_stored = true;
                }
                return Err(error.into());
            }
        }
        Ok(())
    }

    /// Open the file to write at `name`, a new one with the permissions
    /// `mode`. `readable` also allows reading its identity on Windows.
    fn open_file(
        &mut self,
        directory: &Dir,
        place: (&str, &str, &str),
        time: ModifiedTime,
        (readable, mode): (bool, u32),
    ) -> Result<FileTarget, ArchiveError> {
        let target = self.open_target(directory, place, time, (readable, mode))?;
        if let FileTarget::Write { file, .. } = &target {
            self.made_file(file);
        }
        Ok(target)
    }

    fn open_target(
        &mut self,
        directory: &Dir,
        (parent_actual, name, planned): (&str, &str, &str),
        time: ModifiedTime,
        (readable, mode): (bool, u32),
    ) -> Result<FileTarget, ArchiveError> {
        #[cfg(any(unix, windows))]
        if self.options.whole_files {
            let (hidden, file) = create_hidden_file(directory, mode)?;
            return Ok(FileTarget::Write {
                file,
                name: name.to_owned(),
                how: WriteKind::Whole { hidden },
            });
        }
        #[cfg(target_os = "macos")]
        if let Some(reviewed) = &self.reviewed_replacement {
            if !parent_actual.is_empty() {
                return Err(ArchiveError::DestinationChanged);
            }
            reviewed.verify(directory, name)?;
        }
        // Most names are free: on Unix the exclusive create comes first,
        // and what holds a taken name is looked at after. It fails for any
        // file, folder or link there, dangling or not, and follows none.
        // A reviewed replacement expects the file it reviewed instead.
        #[cfg(target_os = "macos")]
        let create_first = self.reviewed_replacement.is_none();
        #[cfg(all(unix, not(target_os = "macos")))]
        let create_first = true;
        #[cfg(unix)]
        if create_first {
            match create_file_with_read(directory, name, readable, mode) {
                Ok(file) => {
                    return Ok(FileTarget::Write {
                        file,
                        name: name.to_owned(),
                        how: WriteKind::New,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        for _ in 0..3 {
            let Some(existing) = probe(directory, name)? else {
                #[cfg(target_os = "macos")]
                if self.reviewed_replacement.is_some() {
                    return Err(ArchiveError::DestinationChanged);
                }
                match create_file_with_read(directory, name, readable, mode) {
                    Ok(file) => {
                        return Ok(FileTarget::Write {
                            file,
                            name: name.to_owned(),
                            how: WriteKind::New,
                        });
                    }
                    // Created by someone else since the check: decide again.
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error.into()),
                }
            };
            self.meets_another(directory, (parent_actual, name, planned), false);
            let choice = self.choice(planned, false);
            let mut decision = self
                .options
                .decide_at(planned, choice, false, &existing, time);
            if let Some(source) = &self.source {
                decision = guard_source(decision, directory, name, source)?;
            }
            return match decision {
                Decision::Skip(reason) => Ok(FileTarget::Skip(reason)),
                Decision::Replace => {
                    let folder = self.homes.absolute(parent_actual);
                    #[cfg(target_os = "macos")]
                    let staged = if self.reviewed_replacement.is_some() {
                        ReplacementStage::new_reviewed(directory, &folder, mode)
                    } else {
                        ReplacementStage::new(directory, &folder, &self.homes, (false, mode))
                    };
                    #[cfg(not(target_os = "macos"))]
                    let staged =
                        ReplacementStage::new(directory, &folder, &self.homes, (false, mode));
                    match staged {
                        Ok((stage, file)) => Ok(FileTarget::Write {
                            file,
                            name: name.to_owned(),
                            how: WriteKind::Replace {
                                stage,
                                choice,
                                time,
                            },
                        }),
                        // Review blocks a replacement without a stage, so
                        // the folder changed since: stop rather than leave
                        // a requested replacement undone.
                        Err(error) => Err(error.into()),
                    }
                }
                Decision::KeepBoth => {
                    let place = (parent_actual, name, planned);
                    let (written, file) = self.keep_both(place, false, |candidate| {
                        create_file_with_read(directory, candidate, readable, mode)
                    })?;
                    Ok(FileTarget::Write {
                        file,
                        name: written,
                        how: WriteKind::KeepBoth,
                    })
                }
                Decision::Merge | Decision::Blocked(_) => {
                    Err(conflict_error(1, vec![planned.to_owned()]))
                }
            };
        }
        Err(ArchiveError::DestinationChanged)
    }

    /// Move `staged` in `stage`, open as `file`, to `name` in `directory`,
    /// with the choices for what exists there now, as [`Self::open_file`]
    /// and [`finish_replace`] place a file written there. Windows renames
    /// the file through its handle, as it publishes a replacement.
    #[cfg(any(unix, windows))]
    fn move_file(
        &mut self,
        directory: &Dir,
        (parent_actual, name): (&str, &str),
        planned: &str,
        time: ModifiedTime,
        (stage, staged, file): (&Dir, &str, &File),
    ) -> Result<Moved, ArchiveError> {
        // The staged name is the held file's until the rename, unless
        // someone with this account's access swapped it.
        // Stage::moves_into declines the move optimization where there is
        // no exclusive rename. Keep the operation unavailable there even
        // if a caller ever bypasses that check.
        #[cfg(all(
            unix,
            not(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))
        ))]
        let rename = |_: &str| Err(io::Error::from(io::ErrorKind::Unsupported));
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
        let held = Handle::from_file(file.try_clone()?.into_std())?;
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
        let rename = |candidate: &str| {
            verify_named_file(stage, staged, &held)?;
            match rename_exclusive(stage, staged, directory, candidate) {
                Err(error) if error.kind() == io::ErrorKind::Unsupported => {
                    rename_over_empty(stage, staged, directory, candidate)
                }
                renamed => renamed,
            }
        };
        #[cfg(windows)]
        let rename = |candidate: &str| {
            arcforge_platform_fs::publish_open_file(
                file,
                directory,
                std::ffi::OsStr::new(candidate),
            )
        };
        #[cfg(windows)]
        let _ = (stage, staged);
        let crossed = std::cell::Cell::new(false);
        let crossing = |renamed: io::Result<()>| {
            if matches!(&renamed, Err(error) if error.kind() == io::ErrorKind::CrossesDevices) {
                crossed.set(true);
            }
            renamed
        };
        let exclusive = |candidate: &str| crossing(rename(candidate));
        for _ in 0..3 {
            let Some(existing) = probe(directory, name)? else {
                match exclusive(name) {
                    Ok(()) => return Ok(Moved::New),
                    // Created by someone else since the check: decide again.
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(_) if crossed.get() => return Ok(Moved::Elsewhere),
                    Err(error) => return Err(error.into()),
                }
            };
            self.meets_another(directory, (parent_actual, name, planned), false);
            let choice = self.choice(planned, false);
            let mut decision = self
                .options
                .decide_at(planned, choice, false, &existing, time);
            if let Some(source) = &self.source {
                decision = guard_source(decision, directory, name, source)?;
            }
            return match decision {
                Decision::Skip(reason) => Ok(Moved::Skip(reason)),
                Decision::Replace => {
                    // On disk before it takes the name, as a replacement
                    // written in place is.
                    crate::durable::sync_all(file)?;
                    let expected = Handle::from_file(file.try_clone()?.into_std())?;
                    #[cfg(unix)]
                    let renamed = verify_named_file(stage, staged, &expected)
                        .and_then(|()| stage.rename(staged, directory, native(name)));
                    #[cfg(windows)]
                    let renamed = arcforge_platform_fs::replace_open_file(file, directory, name);
                    if verify_named_file(directory, &*native(name), &expected).is_ok() {
                        return Ok(Moved::Replaced);
                    }
                    if matches!(&renamed, Err(error) if error.kind() == io::ErrorKind::CrossesDevices)
                    {
                        return Ok(Moved::Elsewhere);
                    }
                    renamed?;
                    Ok(Moved::ChangedAfterRename)
                }
                Decision::KeepBoth => {
                    match self.keep_both((parent_actual, name, planned), false, exclusive) {
                        Ok((written, ())) => Ok(Moved::KeptBoth(written)),
                        Err(_) if crossed.get() => Ok(Moved::Elsewhere),
                        Err(error) => Err(error),
                    }
                }
                Decision::Merge | Decision::Blocked(_) => {
                    Err(conflict_error(1, vec![planned.to_owned()]))
                }
            };
        }
        Err(ArchiveError::DestinationChanged)
    }

    /// Create the first free name for the output `planned`, which wants the
    /// name `name` in the folder `parent_actual`, with `create`, which must
    /// fail with `AlreadyExists` for a name that exists: a Keep Both name, or
    /// the next number for a name that ArcForge gave.
    fn keep_both<T>(
        &mut self,
        (parent_actual, name, planned): (&str, &str, &str),
        is_directory: bool,
        mut create: impl FnMut(&str) -> io::Result<T>,
    ) -> Result<(String, T), ArchiveError> {
        if self.gets_number(planned, is_directory) {
            let (rules, reserved) = (self.rules, &self.reserved);
            let mut made = None;
            let place = (planned, parent_actual);
            let path = self.numbers.next(rules, place, is_directory, |candidate| {
                if reserved.contains(&rules.key(candidate)) {
                    return Ok(false);
                }
                match create(split_path(candidate).1) {
                    Ok(created) => {
                        made = Some(created);
                        Ok(true)
                    }
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
                    Err(error) => Err(error.into()),
                }
            })?;
            self.reserved.insert(rules.key(&path));
            let made = made.expect("the loop ends when a name was created");
            return Ok((split_path(&path).1.to_owned(), made));
        }
        let base = self.rules.to_number(name, is_directory);
        for number in 2..=MAX_KEEP_BOTH {
            let candidate = keep_both_name(&base, number, is_directory);
            let key = self.rules.key(&join(parent_actual, &candidate));
            if self.reserved.contains(&key) {
                continue;
            }
            match create(&candidate) {
                Ok(created) => {
                    self.reserved.insert(key);
                    return Ok((candidate, created));
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        }
        Err(ArchiveError::Unsupported(format!(
            "no free name to keep both copies of {}",
            join(parent_actual, name)
        )))
    }
}

/// Rename `staged` in `stage` to `name` in `directory` unless something has
/// that name. The error is [`io::ErrorKind::Unsupported`] where the system or
/// the file system has no such rename.
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
fn rename_exclusive(stage: &Dir, staged: &str, directory: &Dir, name: &str) -> io::Result<()> {
    #[cfg(test)]
    if crate::archive::provider::test_file_system::refuses_exclusive_rename() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    #[cfg(target_os = "freebsd")]
    {
        arcforge_platform_fs::rename_exclusive(stage, staged, directory, name)
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        use crate::archive::post_action::lacks_exclusive_rename;
        let flags = rustix::fs::RenameFlags::NOREPLACE;
        rustix::fs::renameat_with(stage, staged, directory, &*native(name), flags).map_err(
            |error| {
                if lacks_exclusive_rename(error) {
                    io::ErrorKind::Unsupported.into()
                } else {
                    error.into()
                }
            },
        )
    }
}

/// For a file system without an exclusive rename: take `name` in `directory`
/// with an empty file, which fails when something has it, and rename over that
/// one.
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
fn rename_over_empty(stage: &Dir, staged: &str, directory: &Dir, name: &str) -> io::Result<()> {
    let empty = create_file_with_read(directory, name, false, 0o600)?;
    stage
        .rename(staged, directory, native(name))
        .inspect_err(|_| {
            if empty.metadata().is_ok_and(|empty| empty.len() == 0) {
                let _ = remove_temporary(directory, name, &empty);
            }
        })
}

/// [`rename_over_empty`] for a folder. A folder replaces only an empty one, so
/// nothing that another program puts into the new folder is lost.
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
fn rename_over_empty_folder(
    stage: &Dir,
    staged: &str,
    directory: &Dir,
    name: &str,
) -> io::Result<()> {
    directory.create_dir_with(native(name), &private_directory_builder())?;
    stage
        .rename(staged, directory, native(name))
        .inspect_err(|_| {
            // This removes only an empty folder.
            let _ = directory.remove_dir(native(name));
        })
}

/// A new file under a hidden name in `directory`, which gets its own name by
/// a rename.
#[cfg(any(unix, windows))]
fn create_hidden_file(directory: &Dir, mode: u32) -> io::Result<(String, File)> {
    for _ in 0..100 {
        let name = random_stage_name(".arcforge-extract-", ".part")?;
        match create_movable_file(directory, &name, mode) {
            Ok(file) => return Ok((name, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("no free temporary name for a file"))
}

/// A new file that is renamed when it is complete.
#[cfg(unix)]
fn create_movable_file(directory: &Dir, name: &str, mode: u32) -> io::Result<File> {
    create_file_with_read(directory, name, true, mode)
}

/// A new file open for exclusive writing and renaming, as a replacement's
/// copy is.
#[cfg(windows)]
fn create_movable_file(directory: &Dir, name: &str, _mode: u32) -> io::Result<File> {
    use cap_std::fs::OpenOptionsExt as _;
    let mut options = OpenOptions::new();
    options
        .read(true)
        .write(true)
        .create_new(true)
        .follow(FollowSymlinks::No)
        .access_mode(arcforge_platform_fs::STAGED_ACCESS)
        .share_mode(arcforge_platform_fs::REPLACEMENT_SHARING);
    directory.open_with(native(name), &options)
}

/// Create the file `name` with the permissions `mode`, from which the system
/// takes the umask.
fn create_file_with_read(
    directory: &Dir,
    name: &str,
    readable: bool,
    #[cfg_attr(not(unix), allow(unused_variables))] mode: u32,
) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(readable).write(true).create_new(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.mode(mode);
    }
    directory.open_with(native(name), &options)
}

enum CreatedDirectory {
    Direct,
    #[cfg(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "freebsd",
        windows
    ))]
    Pinned(Dir),
    #[cfg(target_os = "macos")]
    PublishedAclFailure(Dir, io::Error),
}

/// Create folder `name` in `parent`, the output folder at `parent_path`, with
/// the permissions `mode`, from which the system takes the umask.
fn create_output_directory(
    parent: &Dir,
    (_parent_path, name): (&str, &str),
    (restore, require_pin, mode): (bool, bool, u32),
    _homes: &StageHomes,
    _warnings: &mut Vec<String>,
) -> io::Result<CreatedDirectory> {
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    if restore || require_pin {
        return create_pinned_directory(
            parent,
            (_parent_path, name),
            _homes,
            _warnings,
            (require_pin, mode),
        );
    }
    #[cfg(windows)]
    if restore || require_pin {
        let directory = arcforge_platform_fs::create_metadata_directory(parent, name)?;
        return Ok(CreatedDirectory::Pinned(Dir::from_std_file(directory)));
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "freebsd",
        windows
    )))]
    {
        if require_pin {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "The drop requires exclusive directory placement",
            ));
        }
        debug_assert!(!restore);
    }
    parent.create_dir_with(native(name), &directory_builder(mode))?;
    Ok(CreatedDirectory::Direct)
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
fn create_pinned_directory(
    parent: &Dir,
    (parent_path, name): (&str, &str),
    homes: &StageHomes,
    warnings: &mut Vec<String>,
    (require_pin, mode): (bool, u32),
) -> io::Result<CreatedDirectory> {
    if !require_pin
        && let Some(created) = homes.try_shared_directory(parent, (parent_path, name), mode)?
    {
        return Ok(created);
    }
    let folder = homes.absolute(parent_path);
    let stage = match PrivateStage::new(parent, &folder, ".arcforge-folder-", homes) {
        Ok(stage) => stage,
        Err(StageError::Unavailable(message)) if require_pin => {
            return Err(io::Error::other(message));
        }
        Err(StageError::Unavailable(message)) => {
            // Without a stage the folder is made in place. Its contents are
            // extracted, but its time and permissions are not restored,
            // because another account could swap it before they are set.
            homes.note_unavailable(parent, &folder, &message);
            parent.create_dir_with(native(name), &directory_builder(mode))?;
            return Ok(CreatedDirectory::Direct);
        }
        Err(StageError::Io(error)) => return Err(error),
    };
    let result = publish_directory(&stage.directory, parent, (parent_path, name), mode);
    stage.finish_cleanup(parent, warnings);
    result
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
fn publish_directory(
    scratch: &Dir,
    parent: &Dir,
    (_parent_path, name): (&str, &str),
    mode: u32,
) -> io::Result<CreatedDirectory> {
    use cap_std::fs::MetadataExt;

    // Acquire the directory handle before anyone can reach it at its final
    // name. Nothing already at that name can be overwritten by this rename.
    const OUTPUT: &str = stage::OUTPUT;
    scratch.create_dir_with(OUTPUT, &directory_builder(mode))?;
    let pinned = scratch.open_dir_nofollow(OUTPUT)?;
    let rename = || match rename_exclusive(scratch, OUTPUT, parent, name) {
        Err(error) if error.kind() == io::ErrorKind::Unsupported => {
            rename_over_empty_folder(scratch, OUTPUT, parent, name)
        }
        renamed => renamed,
    };
    #[cfg(target_os = "macos")]
    let publish = (|| {
        use rustix::fs::{Mode, fchmod, fstat};

        // An inherited deny rule may limit what the mode would allow.
        // Keep the folder private across the rename until that rule is
        // installed. Preserve the actual mode left by the umask.
        let inheritance = match arcforge_platform_fs::inherited_acl(parent, true)? {
            Some(acl) => {
                let mode = Mode::from_raw_mode(fstat(&pinned)?.st_mode);
                let private = mode & Mode::RWXU;
                if private != mode {
                    fchmod(&pinned, private)?;
                }
                Some((acl, (private != mode).then_some(mode)))
            }
            None => None,
        };
        rename()?;
        Ok::<_, io::Error>(inheritance)
    })();
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    let publish = rename().map(|()| None::<()>);
    let _inheritance = match publish {
        Ok(inheritance) => inheritance,
        Err(error) => {
            let same = scratch.open_dir_nofollow(OUTPUT).and_then(|named| {
                let actual = named.dir_metadata()?;
                let expected = pinned.dir_metadata()?;
                Ok(actual.dev() == expected.dev() && actual.ino() == expected.ino())
            });
            if same.is_ok_and(|same| same) {
                let _ = scratch.remove_dir(OUTPUT);
            }
            return Err(error);
        }
    };
    // Renaming before applying deny-delete rules lets the exclusive
    // creation succeed. Stop before adding children if the ACL fails.
    #[cfg(target_os = "macos")]
    if let Some((acl, restore)) = _inheritance
        && let Err(error) = apply_published_directory_acl(&acl, &pinned).and_then(|()| {
            if let Some(mode) = restore {
                rustix::fs::fchmod(&pinned, mode)?;
            }
            Ok(())
        })
    {
        let path = join(_parent_path, name);
        let error = io::Error::other(format!(
            "Could not apply the inherited ACL or permissions to the newly created empty directory {path:?}: {error}"
        ));
        return Ok(CreatedDirectory::PublishedAclFailure(pinned, error));
    }
    Ok(CreatedDirectory::Pinned(pinned))
}

#[cfg(all(test, target_os = "macos"))]
thread_local! {
    static FAIL_PUBLISHED_DIRECTORY_ACL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(target_os = "macos")]
fn apply_published_directory_acl(
    acl: &arcforge_platform_fs::InheritedAcl,
    directory: &Dir,
) -> io::Result<()> {
    #[cfg(test)]
    if FAIL_PUBLISHED_DIRECTORY_ACL.replace(false) {
        return Err(io::Error::other("fixture ACL write failure"));
    }
    acl.apply(directory)
}

/// Where a stage is: in the destination folder it serves, or in a protected
/// folder elsewhere on that folder's mount.
#[cfg(unix)]
enum Holder {
    Destination,
    Home(std::sync::Arc<StageHome>),
}

/// A private folder for work whose result is renamed into a destination
/// folder when complete. Methods that take `destination` take that folder,
/// whichever folder holds the stage.
#[cfg(unix)]
struct PrivateStage {
    leaf: String,
    /// The stage's absolute path, for messages.
    path: String,
    directory: Dir,
    holder: Holder,
    /// Held while the stage exists. A later run removes a stage whose lock
    /// is free; see [`stage::sweep`].
    lock: Option<std::fs::File>,
}

#[cfg(unix)]
impl PrivateStage {
    /// Make a stage for output renamed into `destination`, the folder at
    /// absolute `destination_path`.
    fn new(
        destination: &Dir,
        destination_path: &Path,
        prefix: &str,
        homes: &StageHomes,
    ) -> Result<Self, StageError> {
        let Some(home) = homes.holder(destination, destination_path)? else {
            homes.sweep_once(destination);
            return Ok(Self::create(
                (destination, destination_path, Holder::Destination),
                destination,
                prefix,
            )?);
        };
        // Unix removes a folder by name, and other accounts can rename
        // entries in a shared destination. A stage there could never be
        // removed safely, so it stays in a protected folder on the same
        // mount, and its contents move from there.
        Self::in_home(destination, &home, prefix, homes)
    }

    /// Make a stage for output renamed into `destination`, the folder at
    /// absolute `destination_path`, in a protected folder elsewhere on its
    /// mount, whatever that folder's protection: what it holds is not
    /// output yet. It takes the folder's group and default ACL, which a
    /// file renamed out of it keeps, or it is not made: a folder whose group
    /// is not one of this user's has none.
    fn outside(
        destination: &Dir,
        destination_path: &Path,
        prefix: &str,
        homes: &StageHomes,
    ) -> Result<Self, StageError> {
        let home = homes.outside(destination, destination_path)?;
        Self::in_home(destination, &home, prefix, homes)
    }

    fn in_home(
        destination: &Dir,
        home: &std::sync::Arc<StageHome>,
        prefix: &str,
        homes: &StageHomes,
    ) -> Result<Self, StageError> {
        if !home.in_session() {
            homes.sweep_once(&home.dir);
        }
        let holder = (&home.dir, home.path.as_path(), Holder::Home(home.clone()));
        let stage = Self::create(holder, destination, prefix)?;
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
        if let Err(error) = stage.inherit_destination_policy(destination) {
            return Err(stage.setup_error(destination, error).into());
        }
        if let Err(error) = stage.verify(destination) {
            return Err(stage.setup_error(destination, error).into());
        }
        Ok(stage)
    }

    /// Make the stage in `holder`, the folder at absolute `holder_path`.
    /// The caller has proved that another unprivileged user cannot replace a
    /// folder owned by this process in `holder` between the exclusive mkdir
    /// and open.
    fn create(
        (holder, holder_path, kind): (&Dir, &Path, Holder),
        destination: &Dir,
        prefix: &str,
    ) -> io::Result<Self> {
        let leaf = random_stage_name(prefix, "")?;
        let path = holder_path.join(&leaf).to_string_lossy().into_owned();
        holder
            .create_dir_with(&leaf, &private_directory_builder())
            .map_err(|error| {
                // A collision with an internal name is not a collision with the
                // requested extraction output.
                io::Error::other(format!(
                    "could not create a private extraction stage in {holder_path:?}: {error}"
                ))
            })?;
        let directory = open_search_directory(holder, &leaf).map_err(|error| {
            io::Error::other(format!("Could not open extraction staging {path:?}: {error}. The temporary directory may remain."))
        })?;
        let mut stage = Self {
            leaf,
            path,
            directory,
            holder: kind,
            lock: None,
        };
        let prepared = stage
            .verify(destination)
            .and_then(|()| stage.prepare(holder))
            .and_then(|()| stage.verify(destination))
            .and_then(|()| stage::lock_stage(&stage.directory));
        match prepared {
            Ok(lock) => {
                stage.lock = Some(lock);
                Ok(stage)
            }
            Err(error) => Err(stage.setup_error(destination, error)),
        }
    }

    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    fn inherit_destination_policy(&self, destination: &Dir) -> io::Result<()> {
        use cap_std::fs::MetadataExt;
        use rustix::fs::{Gid, Mode, fchmod, fchown, fstat};

        let held = self.directory.open(".")?;
        let target = destination.dir_metadata()?;
        let setgid = target.mode() & 0o2000 != 0;
        #[cfg(any(target_os = "macos", target_os = "freebsd"))]
        let group = target.gid();
        #[cfg(target_os = "linux")]
        let group = linux_relocated_stage_group(destination, &target)?;
        if fstat(&held)?.st_gid != group {
            fchown(&held, None, Some(Gid::from_raw(group))).map_err(|error| {
                io::Error::other(format!(
                    "the protected extraction stage could not inherit destination group: {error}"
                ))
            })?;
        }
        let mut current_mode = Mode::from_raw_mode(fstat(&held)?.st_mode);
        if current_mode.contains(Mode::SGID) != setgid {
            current_mode.set(Mode::SGID, setgid);
            fchmod(&held, current_mode)?;
            if Mode::from_raw_mode(fstat(&held)?.st_mode).contains(Mode::SGID) != setgid {
                return Err(io::Error::other(
                    "the protected stage could not retain the inherited group policy",
                ));
            }
        }
        #[cfg(target_os = "linux")]
        inherit_linux_default_acl(destination, &held)?;
        Ok(())
    }

    fn prepare(&self, holder: &Dir) -> io::Result<()> {
        use rustix::fs::{Mode, fstat};
        #[cfg(target_os = "macos")]
        arcforge_platform_fs::clear_staging_acl(&self.directory)?;
        // The private wrapper is internal. Give its owner full access even
        // when the caller's umask masks those bits. The actual output still
        // uses the ordinary creation mode and umask.
        let mode = Mode::from_raw_mode(fstat(&self.directory)?.st_mode);
        if !mode.contains(Mode::RWXU) {
            set_stage_mode(
                holder,
                &self.leaf,
                &self.directory,
                (mode & Mode::SGID) | Mode::RWXU,
            )?;
        }
        Ok(())
    }

    /// The folder that holds the stage by name: `destination` or the home.
    fn holder_dir<'a>(&'a self, destination: &'a Dir) -> &'a Dir {
        match &self.holder {
            Holder::Home(home) => &home.dir,
            Holder::Destination => destination,
        }
    }

    fn verify(&self, destination: &Dir) -> io::Result<()> {
        use cap_std::fs::MetadataExt;
        let open = self.directory.dir_metadata()?;
        let named = self.holder_dir(destination).symlink_metadata(&self.leaf)?;
        if !named.is_dir() || named.dev() != open.dev() || named.ino() != open.ino() {
            return Err(io::Error::other("another folder now has the staging name"));
        }
        if open.dev() != destination.dir_metadata()?.dev() {
            return Err(io::Error::other(
                "the extraction staging folder is on a different filesystem",
            ));
        }
        if !private_stage_volume(&self.directory)? {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                ArchiveError::Unsupported(format!(
                    "the extraction staging folder {:?} is on a file system that does not enforce ownership and permissions",
                    self.path
                )),
            ));
        }
        if open.uid() != rustix::process::geteuid().as_raw() || open.mode() & 0o077 != 0 {
            return Err(io::Error::other(
                "the extraction staging folder is no longer private",
            ));
        }
        Ok(())
    }

    fn remove(&self, destination: &Dir) -> io::Result<()> {
        // Unix removes a directory by name. Only clean up below a folder
        // whose access policy keeps other users from changing that name.
        let holder = self.holder_dir(destination);
        if let Some(exposure) = stage::exposure(holder)? {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("the folder that holds it {}", exposure.text()),
            ));
        }
        self.verify(destination)?;
        stage::unlock_empty_stage(&self.directory)?;
        holder.remove_dir(&self.leaf)
    }

    fn finish_cleanup(&self, destination: &Dir, warnings: &mut Vec<String>) {
        if let Err(error) = self.remove(destination) {
            let outcome = if self.verify(destination).is_err() {
                "Could not confirm cleanup of extraction staging formerly at"
            } else {
                "Could not remove extraction staging at"
            };
            warnings.push(format!("{outcome} {:?}: {error}", self.path));
        }
    }

    fn setup_error(&self, destination: &Dir, cause: io::Error) -> io::Error {
        match self.remove(destination) {
            Ok(()) => cause,
            Err(cleanup) => io::Error::other(format!(
                "Could not prepare extraction staging {:?}: {cause}. Cleanup was not completed: {cleanup}.",
                self.path
            )),
        }
    }
}

#[cfg(target_os = "linux")]
fn linux_mount_id(directory: &Dir) -> io::Result<u64> {
    use std::io::Read as _;

    use rustix::fs::{AtFlags, StatxFlags, statx};
    let fields = StatxFlags::MNT_ID;
    if let Ok(stat) = statx(directory, "", AtFlags::EMPTY_PATH, fields)
        && stat.stx_mask & fields.bits() != 0
    {
        return Ok(stat.stx_mnt_id);
    }

    // fdinfo supplies the mount ID even on kernels predating STATX_MNT_ID.
    let mut info = String::new();
    let fd = rustix_linux_procfs::proc_self_fdinfo_fd(directory)?;
    std::fs::File::from(fd)
        .take(4096)
        .read_to_string(&mut info)?;
    info.lines()
        .find_map(|line| line.strip_prefix("mnt_id:")?.trim().parse().ok())
        .ok_or_else(|| io::Error::other("could not identify the extraction staging mount"))
}

#[cfg(target_os = "linux")]
fn linux_relocated_stage_group(
    parent: &Dir,
    destination: &cap_std::fs::Metadata,
) -> io::Result<u32> {
    use cap_std::fs::MetadataExt;

    use rustix::fs::{Mode, OFlags, fstat, fstatfs, openat};

    let group = destination.gid();
    let effective_group = rustix::process::getegid().as_raw();
    if destination.mode() & 0o2000 != 0 || group == effective_group {
        return Ok(group);
    }

    if fstatfs(parent)?.f_type as u32 == OVERLAYFS_SUPER_MAGIC {
        // OverlayFS does not expose the upper filesystem's group option.
        // An unlinked inode gets the group of an ordinary new output.
        let flags = OFlags::TMPFILE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC;
        let sample = openat(parent, ".", flags, Mode::RUSR | Mode::WUSR).map_err(|error| {
            io::Error::other(format!(
                "could not verify the overlay destination's group policy: {error}"
            ))
        })?;
        return Ok(fstat(sample)?.st_gid);
    }

    // The local filesystem may use the parent group even without SGID.
    // Match the exact mount and inspect only its kernel-reported options.
    let id = linux_mount_id(parent)?.to_string();
    let mounts = io::BufReader::new(std::fs::File::open("/proc/self/mountinfo")?);
    let inherits = linux_mount_table_inherits_group(mounts, id.as_bytes())?
        .ok_or_else(|| io::Error::other("could not verify the destination mount's group policy"))?;
    Ok(if inherits { group } else { effective_group })
}

/// Whether the mount `id` in a mount table gives new files its parent's
/// group, read a line at a time: a host with many mounts has a long table,
/// and only the mount's own line matters.
#[cfg(target_os = "linux")]
fn linux_mount_table_inherits_group(
    mut mounts: impl io::BufRead,
    id: &[u8],
) -> io::Result<Option<bool>> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if mounts.read_until(b'\n', &mut line)? == 0 {
            return Ok(None);
        }
        if line.split(|&byte| byte == b' ').next() == Some(id) {
            return Ok(linux_mount_inherits_group(&line, id));
        }
    }
}

#[cfg(target_os = "linux")]
fn linux_mount_inherits_group(mounts: &[u8], id: &[u8]) -> Option<bool> {
    let mut mount = mounts
        .split(|&byte| byte == b'\n')
        .map(|line| line.split(|&byte| byte == b' '))
        .find_map(|mut fields| (fields.next()? == id).then_some(fields))?;
    mount.find(|&field| field == b"-")?;
    let options = mount.nth(2)?;
    Some(
        options
            .split(|&byte| byte == b',')
            .any(|option| matches!(option, b"grpid" | b"bsdgroups")),
    )
}

/// The default ACL of `folder`, which new entries in it inherit, or `None`.
#[cfg(target_os = "linux")]
fn linux_default_acl(folder: &Dir) -> io::Result<Option<Vec<u8>>> {
    read_default_acl(&folder.open(".")?)
}

#[cfg(target_os = "linux")]
fn read_default_acl(folder: &File) -> io::Result<Option<Vec<u8>>> {
    use rustix::fs::{fgetxattr, fgetxattr_query};
    use rustix::io::Errno;

    match fgetxattr_query(folder, "system.posix_acl_default") {
        Ok(length) if length <= 64 * 1024 => {
            let mut acl = vec![0_u8; length];
            let read = fgetxattr(folder, "system.posix_acl_default", &mut acl[..])?;
            acl.truncate(read);
            Ok(Some(acl))
        }
        Ok(_) => Err(io::Error::other(
            "the folder's ACL exceeds the metadata limit",
        )),
        Err(Errno::NODATA | Errno::NOTSUP) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

#[cfg(target_os = "linux")]
fn inherit_linux_default_acl(parent: &Dir, stage: &File) -> io::Result<()> {
    use rustix::fs::{XattrFlags, fgetxattr, fgetxattr_query, fremovexattr, fsetxattr};
    use rustix::io::Errno;

    const DEFAULT_ACL: &str = "system.posix_acl_default";
    fn no_acl(error: Errno) -> bool {
        error == Errno::NODATA || error == Errno::NOTSUP
    }
    let parent = parent.open(".")?;
    match fgetxattr_query(&parent, DEFAULT_ACL) {
        Ok(length) if length <= 64 * 1024 => {
            let mut acl = vec![0_u8; length];
            let read = fgetxattr(&parent, DEFAULT_ACL, &mut acl[..])?;
            fsetxattr(stage, DEFAULT_ACL, &acl[..read], XattrFlags::empty())?;
        }
        Ok(_) => {
            return Err(io::Error::other(
                "the destination ACL exceeds the metadata limit",
            ));
        }
        Err(error) if no_acl(error) => {
            if let Err(error) = fremovexattr(stage, DEFAULT_ACL)
                && !no_acl(error)
            {
                return Err(error.into());
            }
        }
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

#[cfg(unix)]
fn private_stage_volume(_directory: &Dir) -> io::Result<bool> {
    #[cfg(test)]
    if stage::TEST_WITHOUT_OWNERS.with(std::cell::Cell::get) {
        return Ok(false);
    }
    #[cfg(target_os = "macos")]
    {
        let volume = rustix::fs::fstatfs(_directory)?;
        Ok(macos_stage_permissions(
            volume.f_flags,
            &volume.f_fstypename,
        ))
    }
    #[cfg(target_os = "linux")]
    {
        Ok(linux_stage_permissions(
            rustix::fs::fstatfs(_directory)?.f_type as u32,
        ))
    }
    #[cfg(target_os = "freebsd")]
    {
        super::network_flush::private_volume(_directory)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "freebsd")))]
    Ok(false)
}

#[cfg(target_os = "macos")]
fn macos_stage_permissions(flags: u32, filesystem: &[std::ffi::c_char]) -> bool {
    // Darwin sys/mount.h. A local FAT mount can still synthesize modes and
    // ownership, so require a filesystem with native permissions as well.
    const MNT_LOCAL: u32 = 0x1000;
    const MNT_IGNORE_OWNERSHIP: u32 = 0x0020_0000;
    let name = filesystem
        .iter()
        .map(|&byte| byte as u8)
        .take_while(|&byte| byte != 0);
    flags & (MNT_LOCAL | MNT_IGNORE_OWNERSHIP) == MNT_LOCAL
        && (name.clone().eq(b"apfs".iter().copied()) || name.eq(b"hfs".iter().copied()))
}

#[cfg(target_os = "linux")]
const OVERLAYFS_SUPER_MAGIC: u32 = 0x794c_7630;

#[cfg(target_os = "linux")]
fn linux_stage_permissions(filesystem: u32) -> bool {
    // Linux UAPI linux/magic.h. These drivers enforce local permissions
    // and represent the effective POSIX ACL mask with the group mode bits.
    const EXT_SUPER_MAGIC: u32 = 0xef53;
    const BTRFS_SUPER_MAGIC: u32 = 0x9123_683e;
    const XFS_SUPER_MAGIC: u32 = 0x5846_5342;
    const F2FS_SUPER_MAGIC: u32 = 0xf2f5_2010;
    const TMPFS_MAGIC: u32 = 0x0102_1994;
    const RAMFS_MAGIC: u32 = 0x8584_58f6;
    matches!(
        filesystem,
        EXT_SUPER_MAGIC
            | BTRFS_SUPER_MAGIC
            | XFS_SUPER_MAGIC
            | F2FS_SUPER_MAGIC
            | TMPFS_MAGIC
            | RAMFS_MAGIC
            | OVERLAYFS_SUPER_MAGIC
    )
}

/// Open a directory for identity checks and named child lookups.
fn open_search_directory(parent: &Dir, leaf: &str) -> io::Result<Dir> {
    let opened = parent.open_dir_nofollow(native(leaf));
    // cap-std refuses a name that leaves `parent` with the same error kind,
    // so only a plain name is opened again without it.
    #[cfg(target_os = "macos")]
    if opened
        .as_ref()
        .is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
        && !matches!(leaf, "" | "." | "..")
        && !leaf.contains('/')
    {
        use rustix::fs::{Mode, OFlags, openat};
        // Darwin's sys/fcntl.h defines O_SEARCH as O_EXEC | O_DIRECTORY.
        // A mode or ACL can deny listing while allowing named child access.
        const O_EXEC: OFlags = OFlags::from_bits_retain(0x4000_0000);
        let flags = O_EXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let fd = openat(parent, &*native(leaf), flags, Mode::empty())?;
        return Ok(Dir::from_std_file(fd.into()));
    }
    opened
}

#[cfg(unix)]
fn set_stage_mode(
    _parent: &Dir,
    _leaf: &str,
    directory: &Dir,
    mode: rustix::fs::Mode,
) -> io::Result<()> {
    #[cfg(not(target_os = "freebsd"))]
    use rustix::fs::fchmod;
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{AtFlags, Mode, OFlags, chmodat, fstat, openat};
        // cap-std pins directories with O_PATH on Linux. Use a readable
        // handle to the same inode where the filesystem permits it.
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        match openat(_parent, &*native(_leaf), flags, Mode::empty()) {
            Ok(readable) => {
                let open = fstat(directory)?;
                let named = fstat(&readable)?;
                if open.st_dev != named.st_dev || open.st_ino != named.st_ino {
                    return Err(io::Error::other(
                        "another directory now has the staging name",
                    ));
                }
                Ok(fchmod(&readable, mode)?)
            }
            Err(rustix::io::Errno::ACCESS) => {
                use std::os::fd::{AsFd, AsRawFd};
                // Follow only the kernel's procfs link to our live O_PATH
                // descriptor. This works without fchmodat2 on older kernels.
                let proc_fd = rustix_linux_procfs::proc_self_fd()?;
                let entry = directory.as_fd().as_raw_fd().to_string();
                Ok(chmodat(proc_fd, entry.as_str(), mode, AtFlags::empty())?)
            }
            Err(error) => Err(error.into()),
        }
    }
    #[cfg(target_os = "freebsd")]
    {
        Ok(rustix::fs::chmodat(
            directory,
            "",
            mode,
            rustix::fs::AtFlags::EMPTY_PATH,
        )?)
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    Ok(fchmod(directory, mode)?)
}

/// Where a new file waits until it is complete and takes its name.
enum ReplacementStage {
    /// In a private folder, whose contents no other account can change.
    #[cfg(unix)]
    Private {
        scratch: PrivateStage,
        payload: &'static str,
    },
    /// Under a hidden name beside its own. On Windows the open file keeps
    /// others from changing or renaming it. A Unix volume that keeps no
    /// owners and permissions has no private folder: whoever may change the
    /// file there may as well change the one it becomes.
    Beside { leaf: String, path: PathBuf },
}

impl ReplacementStage {
    /// Stage a file that replaces one in `destination`, the folder at
    /// absolute `destination_path`, or takes a new name there.
    fn new(
        destination: &Dir,
        destination_path: &Path,
        _homes: &StageHomes,
        (_private, mode): (bool, u32),
    ) -> Result<(Self, File), StageError> {
        #[cfg(unix)]
        {
            if private_stage_volume(destination)? {
                let scratch =
                    PrivateStage::new(destination, destination_path, ".arcforge-extract-", _homes)?;
                return Self::open_payload(scratch, destination, stage::PAYLOAD, mode);
            }
            let (leaf, file) = create_hidden_file(destination, mode)?;
            let path = destination_path.join(&leaf);
            Ok((Self::Beside { leaf, path }, file))
        }
        #[cfg(not(unix))]
        {
            let _ = mode;
            for _ in 0..100 {
                let leaf = random_stage_name(".arcforge-extract-", ".part")?;
                let mut options = OpenOptions::new();
                options
                    .write(true)
                    .create_new(true)
                    .follow(FollowSymlinks::No);
                #[cfg(windows)]
                {
                    use cap_std::fs::OpenOptionsExt;
                    options
                        .access_mode(arcforge_platform_fs::REPLACEMENT_ACCESS)
                        .share_mode(if _private {
                            0
                        } else {
                            arcforge_platform_fs::REPLACEMENT_SHARING
                        });
                }
                match destination.open_with(&leaf, &options) {
                    Ok(file) => {
                        let path = destination_path.join(&leaf);
                        return Ok((Self::Beside { leaf, path }, file));
                    }
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error.into()),
                }
            }
            Err(io::Error::other("no free temporary name for a replacement").into())
        }
    }

    #[cfg(unix)]
    fn open_payload(
        scratch: PrivateStage,
        destination: &Dir,
        payload: &'static str,
        mode: u32,
    ) -> Result<(Self, File), StageError> {
        match create_file_with_read(&scratch.directory, payload, true, mode) {
            Ok(file) => Ok((Self::Private { scratch, payload }, file)),
            Err(error) => Err(scratch.setup_error(destination, error).into()),
        }
    }

    /// Keep a potentially displaced original out of temporary session
    /// folders, whose contents are removed after the process ends.
    #[cfg(target_os = "macos")]
    fn new_reviewed(destination: &Dir, path: &Path, mode: u32) -> Result<(Self, File), StageError> {
        if stage::exposure(destination)?.is_some() {
            return Err(io::Error::other(ArchiveError::DestinationChanged).into());
        }
        let scratch = PrivateStage::create(
            (destination, path, Holder::Destination),
            destination,
            ".arcforge-extract-",
        )?;
        Self::open_payload(scratch, destination, stage::REVIEWED_PAYLOAD, mode)
    }

    /// The staged copy's path below the extraction root, where `parent` is
    /// the output folder it replaces a file in, or `None` when the stage is
    /// a private folder, which can be outside the destination.
    fn relative_path(&self, parent: &str) -> Option<String> {
        match self {
            #[cfg(unix)]
            Self::Private { .. } => None,
            Self::Beside { leaf, .. } => Some(join(parent, leaf)),
        }
    }

    /// The staged copy's absolute path, for messages.
    fn path(&self) -> String {
        match self {
            #[cfg(unix)]
            Self::Private { scratch, payload } => join(&scratch.path, payload),
            Self::Beside { path, .. } => path.to_string_lossy().into_owned(),
        }
    }

    /// The folder that holds the staged copy by name, and that name.
    fn location<'a>(&'a self, destination: &'a Dir) -> (&'a Dir, &'a str) {
        match self {
            #[cfg(unix)]
            Self::Private { scratch, payload } => (&scratch.directory, payload),
            Self::Beside { leaf, .. } => (destination, leaf),
        }
    }

    /// Check the folder that holds the staged copy. The copy itself is
    /// checked against its open file before each use of its name.
    fn verify(&self, _destination: &Dir) -> io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::Private { scratch, .. } => scratch.verify(_destination),
            Self::Beside { .. } => Ok(()),
        }
    }
}

fn finish_replacement_stage(
    stage: &ReplacementStage,
    destination: &Dir,
    file: &File,
    discard: bool,
    warnings: &mut Vec<String>,
) {
    let (directory, name) = stage.location(destination);
    if discard && let Err(error) = remove_temporary(directory, name, file) {
        let path = stage.path();
        warnings.push(format!(
            "Could not remove replacement staging at {path:?}: {error}"
        ));
        #[cfg(unix)]
        return;
    }
    #[cfg(unix)]
    if let ReplacementStage::Private { scratch, .. } = stage {
        scratch.finish_cleanup(destination, warnings);
    }
}

fn random_stage_name(prefix: &str, suffix: &str) -> io::Result<String> {
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(format!(
        "{prefix}{:032x}{suffix}",
        u128::from_ne_bytes(random)
    ))
}

enum ReplacementOutcome {
    Published,
    Skipped(SkipReason),
    ChangedAfterRename,
}

/// Rename the complete copy over `name`, after deciding again with what is
/// there now. A folder or the source archive is never replaced, and a link
/// is replaced itself. The result records whether publication was confirmed.
fn finish_replace(
    directory: &Dir,
    staged: (&ReplacementStage, &File),
    (name, planned): (&str, &str),
    choice: ConflictChoice,
    time: ModifiedTime,
    source: Option<&ProtectedInputs>,
    options: &ExtractionOptions,
) -> Result<ReplacementOutcome, ArchiveError> {
    if let Some(existing) = probe(directory, name)? {
        let mut decision = options.decide_at(planned, choice, false, &existing, time);
        if let Some(source) = source {
            decision = guard_source(decision, directory, name, source)?;
        }
        match decision {
            Decision::Replace => {}
            Decision::Skip(reason) => return Ok(ReplacementOutcome::Skipped(reason)),
            _ => return Err(conflict_error(1, vec![planned.to_owned()])),
        }
    }
    let (stage, file) = staged;
    stage
        .verify(directory)
        .map_err(|_| ArchiveError::DestinationChanged)?;
    let (stage_directory, temp) = stage.location(directory);
    let expected = Handle::from_file(file.try_clone()?.into_std())?;
    verify_named_file(stage_directory, temp, &expected)
        .map_err(|_| ArchiveError::DestinationChanged)?;
    #[cfg(target_os = "macos")]
    if let Some(acl) = arcforge_platform_fs::inherited_acl(directory, false)? {
        acl.apply(file)?;
        crate::durable::sync_all(file)?;
    }
    #[cfg(windows)]
    let renamed = arcforge_platform_fs::replace_open_file(file, directory, name);
    #[cfg(not(windows))]
    let renamed = stage_directory.rename(temp, directory, native(name));
    if verify_named_file(directory, &*native(name), &expected).is_ok() {
        return Ok(ReplacementOutcome::Published);
    }
    renamed?;
    Ok(ReplacementOutcome::ChangedAfterRename)
}

/// Remove a temporary copy, but only if the name still holds the file this
/// job created.
fn remove_temporary(_directory: &Dir, _temp: &str, file: &File) -> io::Result<()> {
    #[cfg(windows)]
    {
        arcforge_platform_fs::discard_open_file(file)
    }
    #[cfg(not(windows))]
    {
        let ours = Handle::from_file(file.try_clone()?.into_std())?;
        verify_named_file(_directory, &*native(_temp), &ours)?;
        // A rejected rename may have left an inherited deny-delete rule
        // on our temporary file. Remove it through the verified handle.
        #[cfg(target_os = "macos")]
        arcforge_platform_fs::clear_staging_acl(file)?;
        _directory.remove_file(native(_temp))
    }
}

fn verify_named_file(directory: &Dir, name: impl AsRef<Path>, expected: &Handle) -> io::Result<()> {
    #[cfg(unix)]
    let matches = {
        use cap_std::fs::MetadataExt as _;
        use std::os::unix::fs::MetadataExt as _;
        let named = directory.symlink_metadata(name)?;
        let open = expected.as_file().metadata()?;
        named.is_file() && named.dev() == open.dev() && named.ino() == open.ino()
    };
    #[cfg(not(unix))]
    let matches = {
        let mut options = OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No);
        #[cfg(windows)]
        {
            use cap_std::fs::OpenOptionsExt;
            const FILE_READ_ATTRIBUTES: u32 = 0x0080;
            options.access_mode(FILE_READ_ATTRIBUTES);
        }
        let named = directory.open_with(name, &options)?.into_std();
        named.metadata()?.is_file() && &Handle::from_file(named)? == expected
    };
    if !matches {
        return Err(io::Error::other("another object now has its name"));
    }
    Ok(())
}

/// Record the stream's progress. `local` bytes were copied without the
/// stream and `link` bytes it read were link targets, which no file holds.
fn update_progress(
    progress: &mut dyn FnMut(ExtractionProgress),
    plan: &ExtractionPlan,
    report: &mut ExtractionReport,
    value: StreamProgress,
    (local, link): (u64, u64),
) {
    report.bytes_written = value
        .total_bytes_written
        .saturating_add(local)
        .saturating_sub(link);
    if let Some(incomplete) = &mut report.incomplete {
        incomplete.bytes_written = value.entry_bytes_written;
    }
    publish_progress(
        progress,
        plan,
        report,
        ExtractionPhase::Extracting,
        Some(value.entry_id),
    );
}

fn publish_progress(
    progress: &mut dyn FnMut(ExtractionProgress),
    plan: &ExtractionPlan,
    report: &ExtractionReport,
    phase: ExtractionPhase,
    current_entry: Option<EntryId>,
) {
    progress(ExtractionProgress {
        phase,
        completed_entries: report.completed_entries.len() as u64,
        total_entries: plan.entries.len() as u64,
        bytes_written: report.bytes_written,
        #[cfg(target_os = "macos")]
        total_bytes: if plan.incomplete_byte_total {
            0
        } else {
            plan.total_bytes
        },
        #[cfg(not(target_os = "macos"))]
        total_bytes: plan.total_bytes,
        current_entry,
    });
}

/// Both extraction paths read the mark before creating the destination.
/// On macOS an unreadable mark always stops the job, including when a
/// preference would otherwise omit a known mark.
fn extraction_mark(
    source: Result<Option<DownloadMark>, ArchiveError>,
    omit: bool,
) -> Result<(Option<DownloadMark>, bool), ArchiveError> {
    match source {
        Ok(mark) if omit => Ok((None, mark.is_some())),
        Ok(mark) => Ok((mark, false)),
        #[cfg(not(target_os = "macos"))]
        Err(_) if omit => Ok((None, true)),
        Err(error) => Err(error),
    }
}

/// Sets the source's download mark on what extraction creates and records
/// whether the destination could store it.
struct Marker<'a> {
    mark: Option<&'a DownloadMark>,
    not_stored: bool,
}

impl Marker<'_> {
    fn directory(&mut self, directory: &Dir) -> Result<(), ArchiveError> {
        if let Some(mark) = self.mark
            && !mark.set_on_directory(directory)?
        {
            self.not_stored = true;
        }
        Ok(())
    }

    /// Mark `file`, at `relative` below `root` when it is inside the
    /// destination.
    fn file(
        &mut self,
        file: &cap_std::fs::File,
        root: &Path,
        relative: Option<&str>,
    ) -> Result<(), ArchiveError> {
        if let Some(mark) = self.mark
            && !mark.set_on_file(file, root, relative)?
        {
            self.not_stored = true;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "extraction_damaged_tests.rs"]
pub(in crate::archive) mod damaged_tests;
#[cfg(test)]
#[path = "extraction_tests.rs"]
mod tests;
