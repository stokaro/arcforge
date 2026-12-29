//! Extraction of a whole TAR into a new folder as the archive is read
//! (#871).
//!
//! An extraction from an opened archive plans every output from the index
//! before it writes. This one reads the TAR once, raw or compressed, and
//! writes each entry as it arrives. It keeps only what later entries need:
//! the output paths, for the same collision checks and for links; the
//! links, created after the files; the macOS metadata waiting for its
//! item; and, with metadata, the folders whose times are set at the end.
//!
//! Each entry gets the checks of a planned one, with the same texts: the
//! filename policy, the path policy, the kinds that can be extracted, the
//! limits and the collisions with the outputs before it. A later entry
//! with the path of an earlier one replaces it, as tar writes it over the
//! earlier one and as the plan of an opened TAR keeps only the later one;
//! the earlier one is removed only once the later one passed its checks.
//! A name that the destination cannot use, or that is taken, is changed as
//! the entry arrives (#1059): see [`super::order`], which a plan of the same
//! extraction follows too.
//! What differs is when a check fails: as the entry arrives, with the
//! entries before it written, instead of before anything is written. A
//! stop before any entry is written leaves no folder, and the file to an
//! open. The space needed is not known before the end, so it is not
//! checked before writing; the free-space reserve still stops a write.
//!
//! macOS metadata is paired as it comes. A member that describes an item
//! written earlier is applied to it, reopened and checked; one that comes
//! first waits for its item, up to the bound of an extraction from an
//! opened archive. A member whose item never comes is written as a file at
//! the end, as an opened archive writes a member it cannot pair. What
//! cannot be known as entries arrive is known later than in a plan: a
//! second member for an item that already has its metadata is written as
//! a file, and an item replaced by a later entry keeps no metadata applied
//! to the earlier one.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::path::Path;
use std::time::Instant;

use cap_fs_ext::DirExt as _;
use cap_std::fs::{Dir, File};

use super::super::apple_double::{self as format, NotAppliedMetadata};
use super::super::apple_double_index::{apple_double_describes, classify};
use super::super::native_names::{native, planned_name};
use super::super::registry::SparseSink as _;
use super::super::registry::{builtin_registry, snapshot_id};
use super::super::source::{FileState, HostFile, OpenRequest, Route, SplitName};
use super::super::tar::Piece;
use super::super::tar::streaming::{Next, StreamedMember, TarStream};
use super::super::tar::{self, TAR_PROVIDER, damage_warning, extraction_metadata_policy};
use super::apple_double::{MAX_WAITING_BYTES, folder_identity, set_on};
use super::disk_names::has_second_names;
use super::links::{Identity, Target, create_symlink, refusal_text};
use super::metadata::{Restored, restore_time, with_owner_write};
use super::order::{Arrival, InOrder, Naming, Placed};
use super::{
    AppleDoubleChoice, AppleDoubleContent, AppleDoubleOutcome, AppleDoubleSkip, ArchiveEntry,
    ArchiveError, CancellationToken, ChangedName, CreatedDirectory, DestinationParent,
    DownloadMarkOutcome, EXTRACTED_MARK_NOT_KEPT, EntryId, EntryKind, EntryLink,
    ExtractionEntryMetadata, ExtractionLimits, ExtractionMetadataReport, ExtractionOptions,
    ExtractionPhase, ExtractionProgress, ExtractionReport, ExtractionStatus, GuessedName,
    IncompleteExtractionEntry, Marker, NameChoice, NameRules, PathNode, Placement, Quoted, Root,
    SEQUESTERED_FOLDER, SkipReason, SkippedOutput, SpaceGuard, StageHomes, Usual, Volume,
    below_destination, check_job, check_options, check_reach, checking, create_file_with_read,
    create_output_directory, directory_identity, flush_failed, folder_metadata, holes,
    network_flush, open_path, open_search_directory, output_kind, output_path, path_notes,
    relative_name, require_absent_extraction_target, root_builder, split_path,
    validated_apple_double_path, written_below,
};
use crate::archive::AppleDoubleResult;

/// What [`extract_archive_streaming`] did.
#[derive(Debug)]
pub enum StreamedExtraction {
    /// The archive was extracted as it was read.
    Extracted(Box<StreamedReport>),
    /// Streaming does not apply, or stopped before it wrote any entry, for
    /// the reason given, and nothing is left. Open the archive and extract
    /// it as usual.
    NotStreamed(&'static str),
}

/// The report of an extraction that read the archive once.
#[derive(Debug)]
pub struct StreamedReport {
    /// A snapshot ID, as an open makes one. No snapshot is kept.
    pub snapshot_id: String,
    /// The metadata revision an open of the same file has; empty when the
    /// extraction stopped before the end of the archive.
    pub metadata_revision: String,
    pub report: ExtractionReport,
    /// Bytes read from the archive file.
    pub bytes_read: u64,
    /// Bytes of the TAR read: the decoded bytes of a compressed TAR.
    pub tar_bytes: u64,
}

/// Why streaming does not apply to an extraction with `options`.
pub(super) fn options_refuse(options: &ExtractionOptions) -> Option<&'static str> {
    if options.placement != Placement::NewDirectory {
        Some("the extraction writes into an existing folder")
    } else if options.flatten {
        Some("a flat extraction names its files from every entry")
    } else if options.skip_empty_folders {
        Some("leaving out empty folders needs every entry first")
    } else if options.names == NameChoice::Stop {
        Some("every name is checked before anything is written")
    } else if !options.choices.is_empty() {
        Some("choices for single paths belong to a reviewed plan")
    } else {
        None
    }
}

/// Extract every entry of the archive at `path` into the new folder
/// `destination` as the archive is read, when `request` opens the file as
/// a TAR, raw or compressed, and `options` place every entry in a new
/// folder with the archive's folders. A compressed TAR is decoded once.
///
/// [`StreamedExtraction::NotStreamed`] says that streaming does not apply,
/// or that the pass stopped before it wrote any entry, such as at damage
/// in the first member or a refusal of the first entry: nothing is left,
/// and an open decides. `Err` means that nothing was written, as for
/// [`super::extract_archive_with`]. Otherwise every outcome is a report: a
/// refused entry, an error or a cancel leaves the entries before it
/// written, as a failed extraction from an opened archive leaves what it
/// wrote. Damage after complete entries ends the pass as it ends a
/// listing, with those entries; a warning says where, as it does in an
/// extraction of every entry of the opened archive.
pub fn extract_archive_streaming(
    path: &Path,
    request: &OpenRequest<'_>,
    destination: &Path,
    options: &ExtractionOptions,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<StreamedExtraction, ArchiveError> {
    if let Some(reason) = options_refuse(options) {
        return Ok(StreamedExtraction::NotStreamed(reason));
    }
    if SplitName::of(path).is_some() {
        return Ok(StreamedExtraction::NotStreamed(
            "a numbered part may belong to a split archive",
        ));
    }
    request
        .policy
        .validate()
        .map_err(ArchiveError::Unsupported)?;
    // The file is opened more than once on the way.
    let state = request.since.clone().or_else(|| FileState::of(path).ok());
    // The interpretation an open would take, found as an open finds it.
    let detection = builtin_registry().detect(path, request.budget, request.limits)?;
    let chosen = match request.open_as {
        Some(choice) => detection.find(choice).ok(),
        None => detection
            .default
            .and_then(|index| detection.interpretations.get(index)),
    };
    if !chosen.is_some_and(|chosen| {
        chosen.provider == TAR_PROVIDER
            && chosen.is_whole(detection.length)
            && chosen.route == Route::Window
    }) {
        return Ok(StreamedExtraction::NotStreamed(
            "the file is not a whole TAR archive",
        ));
    }
    let file = HostFile::open_selected(path)?;
    // An open says what is wrong with a set.
    let unknown = tar::volumes::Ending::Unknown;
    let set = tar::volumes::open_set(path, &file, unknown, request.sidecars, request.budget);
    if !matches!(set, Ok(None)) || tar::volumes::has_later_label(&file)? {
        return Ok(StreamedExtraction::NotStreamed(
            "the file is one of several volumes",
        ));
    }
    drop(file);
    stream_tar(
        path,
        state.as_ref(),
        request,
        destination,
        options,
        (limits, cancel),
        progress,
    )
}

fn stream_tar(
    path: &Path,
    state: Option<&FileState>,
    request: &OpenRequest<'_>,
    destination: &Path,
    options: &ExtractionOptions,
    (limits, cancel): (&ExtractionLimits, &CancellationToken),
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<StreamedExtraction, ArchiveError> {
    let started = Instant::now();
    progress(checking());
    check_options(options)?;
    if !options.apple_double.is_available() {
        return Err(ArchiveError::Unsupported(
            "only macOS can apply AppleDouble members as metadata; keep them as ._ files or leave them out".into(),
        ));
    }
    let mut stream = TarStream::open(
        path,
        request.policy,
        request.limits,
        (&limits.stream, cancel, started),
    )?;
    // A mark that cannot be read stops an extraction that keeps it, not
    // one that leaves it out.
    let (mark, left_out) = if options.leave_out_download_mark {
        (None, !matches!(stream.download_mark(), Ok(None)))
    } else {
        (stream.download_mark()?, false)
    };
    // The first entry is read before the destination is created: an
    // archive damaged before it fails as its open does, with nothing
    // written.
    let first = stream.next()?;
    let snapshot_id = snapshot_id()?;
    let target = DestinationParent::open(
        destination,
        "choose a new directory under an existing parent",
    )?;
    check_job(started, limits, cancel)?;
    target.verify_parent()?;
    require_absent_extraction_target(&target)?;
    target
        .parent
        .create_dir_with(&target.leaf, &root_builder(options))
        .map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                target.exists_error()
            } else {
                ArchiveError::from(error)
            }
        })?;
    // From here on every outcome is a report.
    let root = Root::New(target);
    let display_root = root.path().to_owned();
    let mut report = ExtractionReport {
        destination: display_root.to_string_lossy().into_owned(),
        destination_created: true,
        status: ExtractionStatus::Completed,
        entries_planned: 0,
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
        retained: None,
        skipped: Vec::new(),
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
        metadata_policy: Some(extraction_metadata_policy(options.preserve_metadata)),
        warnings: Vec::new(),
        apple_double: Vec::new(),
    };
    let mut marker = Marker {
        mark: mark.as_ref(),
        not_stored: false,
    };
    let homes = StageHomes::new(&display_root);
    let mut outcomes = BTreeMap::new();
    let mut relative = HashSet::new();
    let mut ledger = Ledger::default();
    let mut ended = None;
    let mut identity = None;
    // The folders made before a stop that wrote no entry.
    let mut unwritten = None;
    let operation = (|| -> Result<(), ArchiveError> {
        let root_dir = root.open(&mut identity)?;
        marker.directory(&root_dir)?;
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
        if options.preserve_metadata {
            homes.new_tree(&root_dir);
        }
        let mut writer = Writer {
            options,
            limits,
            cancel,
            started,
            root: &root,
            identity: identity.as_ref(),
            root_dir: &root_dir,
            display_root: &display_root,
            volume: Volume::of(&root_dir, &display_root),
            rules: NameRules::of(&root_dir),
            second_names: has_second_names(&root_dir),
            names: InOrder::default(),
            homes: &homes,
            marker: &mut marker,
            report: &mut report,
            progress: &mut *progress,
            outcomes: &mut outcomes,
            relative: &mut relative,
            ledger: &mut ledger,
            replaced: None,
            nodes: BTreeMap::new(),
            plan_bytes: 0,
            total_bytes: 0,
            seen: 0,
            last_folder: None,
            others: HashMap::new(),
            deferred: BTreeMap::new(),
            folders: HashMap::new(),
            unused_folders: false,
            held_folders: BTreeMap::new(),
            #[cfg(windows)]
            pinned: HashMap::new(),
            apple: Apple::default(),
        };
        let written = (|| {
            if let Err(error) = writer.walk(&mut stream, first) {
                if writer.ledger.done_count == 0 && writer.report.incomplete.is_none() {
                    unwritten = Some(writer.created_folders());
                }
                return Err(error);
            }
            writer.check()?;
            writer.finish_links()?;
            writer.finish_apple_double()?;
            writer.finish_held_folders()?;
            writer.remove_unused_folders()?;
            writer.check()?;
            writer.publish(ExtractionPhase::Finalizing, None);
            let pass = stream.finish()?;
            // The pass checked the file since it opened it. What the file was before
            // that decided how it is read, and a shorter one can end like a whole one.
            state.map_or(Ok(()), FileState::check)?;
            root.verify(writer.identity)?;
            writer.finish_folders()?;
            ended = Some(pass);
            Ok(())
        })();
        writer.report.changed_names = writer.changed_names();
        written
    })()
    .map_err(|error| match state {
        Some(state) => state.or_changed(error),
        None => error,
    });
    // Release the locked stage before testing whether an unwritten
    // output tree is empty enough to remove.
    report.warnings.extend(homes.take_warnings());
    // A stop before any entry was written, other than a cancel, leaves no
    // folder: the file is left to an open, which refuses or diagnoses it
    // before writing, as it would have without streaming.
    if let (Err(error), Some(created)) = (&operation, &unwritten)
        && *error != ArchiveError::Cancelled
        && remove_unwritten(&root, identity.take(), created)
    {
        return Ok(StreamedExtraction::NotStreamed(
            "the extraction stopped before it wrote anything",
        ));
    }
    report.apple_double = outcomes.into_values().collect();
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
    // As an extraction from the opened archive reports it.
    if operation.is_ok()
        && let Some(ended) = &ended
        && let Some((offset, reason)) = &ended.damage
    {
        report.archive_damage = Some(damage_warning(*offset, reason, ended.doubt));
        report.contents_in_doubt = ended.doubt;
        report.warnings.extend(report.archive_damage.clone());
    }
    if ended.as_ref().is_some_and(|ended| ended.no_end_marker) {
        report.warnings.push(tar::NO_END_MARKER.into());
    }
    ledger.settle(&mut report);
    report.relative_paths = written_below(&relative, &report);
    report.warnings.extend(path_notes(&report.skipped, limits));
    if let Err(error) = operation {
        report.status = if error == ArchiveError::Cancelled {
            ExtractionStatus::Cancelled
        } else {
            ExtractionStatus::Failed
        };
        report.error = Some(error);
    }
    let (metadata_revision, bytes_read, tar_bytes) = ended.map_or_else(
        || (String::new(), 0, 0),
        |ended| (ended.metadata_revision, ended.bytes_read, ended.tar_bytes),
    );
    Ok(StreamedExtraction::Extracted(Box::new(StreamedReport {
        snapshot_id,
        metadata_revision,
        report,
        bytes_read,
        tar_bytes,
    })))
}

/// Remove what a pass that wrote no entry made: the folders it `created`,
/// deepest first, and then the new folder, checked to be the one made. A
/// folder that is not empty keeps it and the folders above it. `identity`
/// holds the new folder open, which on Windows keeps it from being removed,
/// so it is closed after the last check.
fn remove_unwritten(root: &Root, identity: Option<same_file::Handle>, created: &[String]) -> bool {
    let (Root::New(target), Some(identity)) = (root, identity) else {
        return false;
    };
    let removed = (|| -> Result<(), ArchiveError> {
        let root_dir = target.parent.open_dir_nofollow(&target.leaf)?;
        if directory_identity(&root_dir)? != identity {
            return Err(ArchiveError::DestinationChanged);
        }
        for path in created {
            let (parent, name) = split_path(path);
            open_path(&root_dir, parent)?.remove_dir(native(name))?;
        }
        drop(root_dir);
        root.verify(Some(&identity))?;
        drop(identity);
        target.parent.remove_dir(&target.leaf)?;
        Ok(())
    })();
    removed.is_ok()
}

#[cfg(test)]
thread_local! {
    static VISITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Count `count` records or members that the report's bookkeeping visits
/// on this thread, which a test bounds: replacing an entry must not cost a
/// pass over what came before it.
fn visited(count: usize) {
    #[cfg(test)]
    VISITS.with(|visits| visits.set(visits.get().saturating_add(count as u64)));
    #[cfg(not(test))]
    let _ = count;
}

/// The visits counted on this thread since the last call.
#[cfg(test)]
pub(in crate::archive) fn take_visits() -> u64 {
    VISITS.with(|visits| visits.replace(0))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Flow {
    Continue,
    /// The archive is damaged here: the pass ends.
    Stop,
}

/// What an output path holds so far.
#[derive(Clone, Debug)]
enum Out {
    /// A folder; `identity` when this extraction pinned it at creation.
    Folder {
        created: bool,
        identity: Option<Identity>,
    },
    /// A file this extraction wrote, or a hard link it created.
    File {
        identity: Identity,
        /// The metadata restored on it, kept when macOS metadata is set
        /// on it later, and counted in the report.
        restored: Restored,
        hard_link: bool,
        /// The bytes written for it, which the report counts.
        bytes: u64,
    },
    /// A link created after the files.
    Deferred(EntryId),
    /// A hard link that names nothing it could be a link to. It is not
    /// written, and has its name only so that a plan can give the same ones.
    Unresolved,
    /// A symbolic link, created at the end or refused, with its target: a
    /// hard link to it is the same link, or refused the same way.
    Symbolic(String),
    /// Nothing is on disk for it, or a link created at the end.
    Nothing,
}

/// An output path, as a plan holds it, and what it holds so far.
struct Node {
    path: PathNode,
    out: Out,
}

impl From<PathNode> for Node {
    fn from(path: PathNode) -> Self {
        let out = if path.directory {
            Out::Folder {
                created: false,
                identity: None,
            }
        } else {
            Out::Nothing
        };
        Self { path, out }
    }
}

impl AsRef<PathNode> for Node {
    fn as_ref(&self) -> &PathNode {
        &self.path
    }
}

impl AsMut<PathNode> for Node {
    fn as_mut(&mut self) -> &mut PathNode {
        &mut self.path
    }
}

/// A link waiting for the files.
struct Deferred {
    path: String,
    entry: ArchiveEntry,
    kind: DeferredKind,
}

enum DeferredKind {
    Symbolic(Target),
    /// A hard link to a name no entry before it has: the latest entry with
    /// that name, once every entry is known.
    HardLink(String),
}

/// The metadata of a folder entry, set at the end, after its contents.
struct FolderMetadata {
    identity: Identity,
    metadata: FolderEntry,
    /// The handle the folder was made with, on Windows.
    #[cfg(windows)]
    directory: Option<Dir>,
}

/// What a folder gets at the end.
enum FolderEntry {
    /// The metadata of its entry, as the user asked for it.
    Preserved(ExtractionEntryMetadata),
    /// Its time, and no more access than its entry gives.
    #[cfg_attr(not(unix), allow(dead_code))]
    Usual(Usual),
}

/// An AppleDouble member read before the item it describes.
struct Waiting {
    entry: ArchiveEntry,
    bytes: Vec<u8>,
}

/// The macOS metadata of the pass.
#[derive(Default)]
struct Apple {
    /// Members with metadata waiting for their item, by the path they
    /// describe.
    waiting: HashMap<String, Waiting>,
    waiting_bytes: u64,
    /// How many members with metadata describe each path.
    describers: HashMap<String, u32>,
    /// Members applied or left out under `__MACOSX`, by their path.
    held: BTreeSet<String>,
    /// `._.` members with metadata that Keep does not write, waiting to
    /// learn whether they describe a folder of the archive.
    trailing: Vec<(ArchiveEntry, String)>,
    /// Members Keep wrote as files: entry, path and the path described.
    kept: Vec<(EntryId, String, String)>,
    /// The members counted in `describers`.
    counted: Ids,
}

/// A set of entry IDs, which a pass numbers from 0: a bit each.
#[derive(Default)]
struct Ids(Vec<u64>);

impl Ids {
    fn place(id: EntryId) -> (usize, u64) {
        ((id / 64) as usize, 1 << (id % 64))
    }

    /// Add `id`; whether it was not in the set.
    fn insert(&mut self, id: EntryId) -> bool {
        let (word, bit) = Self::place(id);
        if word >= self.0.len() {
            self.0.resize(word + 1, 0);
        }
        let new = self.0[word] & bit == 0;
        self.0[word] |= bit;
        new
    }

    /// Take `id` out; whether it was in the set.
    fn remove(&mut self, id: EntryId) -> bool {
        let (word, bit) = Self::place(id);
        match self.0.get_mut(word) {
            Some(bits) if *bits & bit != 0 => {
                *bits &= !bit;
                true
            }
            _ => false,
        }
    }

    fn contains(&self, id: EntryId) -> bool {
        let (word, bit) = Self::place(id);
        self.0.get(word).is_some_and(|bits| bits & bit != 0)
    }
}

/// What the report lists, kept so that what a replaced entry left in it
/// is taken back without a pass over the lists: an entry that is gone is
/// marked, and the lists are settled once, when the pass ends.
#[derive(Default)]
struct Ledger {
    /// The outputs, each with the entry that wrote it.
    outputs: Vec<(EntryId, String)>,
    /// The entries complete so far, and how many there are.
    done: Ids,
    done_count: u64,
    /// The entries a later one replaced: of what they left in the report,
    /// only their `superseded` skip stays.
    gone: Ids,
    /// The warnings about one entry, by their place in the report's.
    warned: HashMap<EntryId, Vec<usize>>,
}

impl Ledger {
    /// Put the lists in `report`, without what replaced entries left.
    fn settle(self, report: &mut ExtractionReport) {
        let Self {
            outputs,
            done,
            gone,
            ..
        } = self;
        visited(
            report.completed_entries.len()
                + outputs.len()
                + report.skipped.len()
                + report.warnings.len(),
        );
        report.completed_entries.retain(|&id| done.contains(id));
        report.outputs = outputs
            .into_iter()
            .filter(|(id, _)| !gone.contains(*id))
            .map(|(_, path)| path)
            .collect();
        report.skipped.retain(|skipped| {
            skipped.reason == SkipReason::Superseded
                || !skipped.entry_id.is_some_and(|id| gone.contains(id))
        });
        // A warning taken back was left empty.
        report.warnings.retain(|warning| !warning.is_empty());
    }
}

/// An entry that has no output path, such as a skipped one.
struct Other {
    id: EntryId,
    directory: bool,
    /// Where its skip is in the report.
    skip: Option<usize>,
}

/// What an entry replaces. It is taken out of what later checks see when
/// the entry arrives, and removed from the disk and the report only once
/// the entry passed them: a refused entry leaves it as it was.
struct Replaced {
    /// The entry that replaces it.
    by: EntryId,
    earlier: EntryId,
    /// The path in the archive that both have.
    path: String,
    was: Was,
    /// Both are folders: it is one folder that comes again, and nothing is left
    /// out.
    same_folder: bool,
    /// What a member with macOS metadata described, when it counted.
    describes: Option<String>,
}

enum Was {
    /// A folder that holds outputs, or that a later folder entry keeps, by
    /// its key, and whether its record was that of a folder merged with it.
    Folder {
        key: String,
        merged_owner: bool,
    },
    /// An output path, taken out of the outputs.
    Node(Node),
    Other(Other),
    /// A member with macOS metadata that waited for its item.
    Waiting(Box<Waiting>),
}

struct Writer<'w, 'm> {
    options: &'w ExtractionOptions,
    limits: &'w ExtractionLimits,
    cancel: &'w CancellationToken,
    started: Instant,
    root: &'w Root,
    identity: Option<&'w same_file::Handle>,
    root_dir: &'w Dir,
    display_root: &'w Path,
    volume: Volume,
    /// What the destination does with names.
    rules: NameRules,
    /// Whether the disk can have a name for an item with another name too.
    second_names: bool,
    /// The names that are not the archive's.
    names: InOrder,
    homes: &'w StageHomes,
    marker: &'w mut Marker<'m>,
    report: &'w mut ExtractionReport,
    progress: &'w mut dyn FnMut(ExtractionProgress),
    outcomes: &'w mut BTreeMap<EntryId, AppleDoubleOutcome>,
    /// The entries whose path in the archive is not the one below the
    /// destination.
    relative: &'w mut HashSet<EntryId>,
    ledger: &'w mut Ledger,
    /// What the entry being taken replaces, until it is checked.
    replaced: Option<Replaced>,
    nodes: BTreeMap<String, Node>,
    plan_bytes: usize,
    total_bytes: u64,
    /// Entries read, skipped ones included.
    seen: u64,
    /// The folder the last file went into, known to exist.
    last_folder: Option<(String, Option<Identity>)>,
    /// Entries that have no output path, such as skipped ones, by path.
    others: HashMap<String, Other>,
    deferred: BTreeMap<EntryId, Deferred>,
    folders: HashMap<String, FolderMetadata>,
    /// Whether a folder can have been made that nothing is left in.
    unused_folders: bool,
    /// Folder entries under `__MACOSX`, made only for something written
    /// in them, or at the end when no applied member was in them.
    held_folders: BTreeMap<String, ArchiveEntry>,
    /// The folders made with metadata, by path. Only the handle a folder
    /// was made with may set its time on Windows; elsewhere the folder is
    /// opened again at the end, as a process may hold few handles.
    #[cfg(windows)]
    pinned: HashMap<String, Dir>,
    apple: Apple,
}

/// A failed stream may need to remove the partial file. An exclusive
/// whole-path create has no parent handle. Only use that path when the
/// extraction already recorded the parent identity at publication.
enum CleanupParent {
    Open(Dir),
    Recorded(Identity),
}

impl CleanupParent {
    fn open(self, root: &Dir, path: &str) -> Result<Dir, ArchiveError> {
        match self {
            Self::Open(parent) => Ok(parent),
            Self::Recorded(expected) => {
                let current =
                    open_path(root, path).map_err(|_| ArchiveError::DestinationChanged)?;
                if folder_identity(&current)? != expected {
                    return Err(ArchiveError::DestinationChanged);
                }
                Ok(current)
            }
        }
    }
}

/// Where a file's bytes come from.
enum Data<'d> {
    Stream(&'d mut TarStream),
    Bytes(Vec<u8>),
    /// A file this extraction wrote: the source of a hard link the file
    /// system did not create.
    Written(File),
}

/// Why a file's bytes were not all written.
enum Copy {
    /// The archive is damaged in the entry's data.
    Damaged,
    /// The archive is damaged in the data of its first member.
    Early(ArchiveError),
    Failed(ArchiveError),
}

/// What an item that a member describes is.
#[derive(Clone, Copy)]
enum Item<'i> {
    /// A file this extraction wrote, still open.
    File(&'i File),
    /// A folder this extraction created.
    Folder(&'i Dir),
    /// An item this extraction did not write.
    NotWritten,
    /// A link, which has no metadata of its own.
    Link,
    /// An entry that is not extracted.
    NotExtracted,
}

/// What the choice did with a member: the metadata applied and left out.
type Applied = Result<(Vec<String>, Vec<NotAppliedMetadata>), AppleDoubleSkip>;

/// What the name a hard link names held when the link arrived.
enum Found {
    File,
    /// A symbolic link, with its link.
    Symbolic(Option<EntryLink>),
    /// Nothing yet, or a hard link that waits too.
    Later,
    /// Something a hard link cannot name.
    Unresolved,
}

/// What a hard link that waited ends at.
enum Terminal {
    File(String),
    Symbolic(String),
    Unresolved,
}

impl Writer<'_, '_> {
    fn check(&self) -> Result<(), ArchiveError> {
        check_job(self.started, self.limits, self.cancel)
    }

    fn publish(&mut self, phase: ExtractionPhase, current: Option<EntryId>) {
        (self.progress)(ExtractionProgress {
            phase,
            completed_entries: self.ledger.done_count,
            total_entries: 0,
            bytes_written: self.report.bytes_written,
            total_bytes: 0,
            current_entry: current,
        });
    }

    /// The output of the item at `path` in the archive.
    fn node(&self, path: &str) -> Option<&Node> {
        let key = self.names.output_of(&self.nodes, self.rules, path)?;
        self.nodes.get(&key)
    }

    /// Where the item at `path` in the archive is written, or `path` when it
    /// has no output.
    fn written_at(&self, path: &str) -> String {
        self.node(path)
            .map_or_else(|| path.to_owned(), |node| node.path.spelling.clone())
    }

    /// The output at `path` in the destination.
    fn node_at(&self, path: &str) -> Option<&Node> {
        self.nodes
            .get(&self.rules.key(path))
            .filter(|node| node.path.spelling == path)
    }

    fn node_at_mut(&mut self, path: &str) -> Option<&mut Node> {
        self.nodes
            .get_mut(&self.rules.key(path))
            .filter(|node| node.path.spelling == path)
    }

    /// The names of what was written that are not the archive's.
    fn changed_names(&self) -> Vec<ChangedName> {
        let outputs: HashSet<&str> = if self.nodes.values().any(|node| node.path.archived.is_some())
        {
            let outputs = self.ledger.outputs.iter();
            outputs
                .filter(|(id, _)| !self.ledger.gone.contains(*id))
                .map(|(_, path)| &**path)
                .collect()
        } else {
            HashSet::new()
        };
        let written = self.nodes.values().filter(|node| match node.out {
            Out::Folder { created, .. } => created,
            _ => outputs.contains(&*node.path.spelling),
        });
        self.names.changed(written.map(|node| &node.path))
    }

    /// The next free name for the output at `path`, which something else has
    /// in the destination.
    fn renumber(&mut self, path: &str) -> Result<String, ArchiveError> {
        self.check()?;
        let (started, limits, cancel) = (self.started, self.limits, self.cancel);
        let key = self.rules.key(path);
        self.names.renumber(
            &mut self.nodes,
            &key,
            &mut Naming {
                rules: self.rules,
                limits,
                plan_bytes: &mut self.plan_bytes,
                disk: self.second_names.then_some(self.root_dir),
                leaves: None,
                check: &|| check_job(started, limits, cancel),
            },
        )
    }

    fn set_out(&mut self, path: &str, out: Out) {
        if let Some(node) = self.node_at_mut(path) {
            node.out = out;
        }
    }

    fn skip(&mut self, id: EntryId, path: String, reason: SkipReason) {
        self.report.skipped.push(SkippedOutput {
            entry_id: Some(id),
            path,
            reason,
        });
    }

    /// Skip an entry that has no output path, as a plan skips it.
    fn leave(&mut self, entry: &ArchiveEntry, reason: SkipReason) {
        self.leave_at(entry, entry.name.display.clone(), reason);
    }

    /// Skip an entry, and report it with `path`.
    fn leave_at(&mut self, entry: &ArchiveEntry, path: String, reason: SkipReason) {
        self.others.insert(
            entry.name.display.trim_end_matches('/').to_owned(),
            Other {
                id: entry.id,
                directory: entry.kind == EntryKind::Directory,
                skip: Some(self.report.skipped.len()),
            },
        );
        self.skip(entry.id, path, reason);
    }

    /// Entry `id` is complete.
    fn complete(&mut self, id: EntryId) {
        self.report.completed_entries.push(id);
        if self.ledger.done.insert(id) {
            self.ledger.done_count += 1;
        }
    }

    /// Entry `id` wrote the output `path`.
    fn listed(&mut self, id: EntryId, path: &str) {
        self.ledger.outputs.push((id, path.to_owned()));
    }

    /// A warning about entry `id`, taken back if a later entry replaces it.
    fn warn(&mut self, id: EntryId, warning: String) {
        let from = self.report.warnings.len();
        self.report.warnings.push(warning);
        self.noted(id, from);
    }

    /// The warnings added since there were `from` are about entry `id`.
    fn noted(&mut self, id: EntryId, from: usize) {
        let to = self.report.warnings.len();
        if from < to {
            self.ledger.warned.entry(id).or_default().extend(from..to);
        }
    }

    /// Take back what the entry `earlier`, which a later one replaced, left
    /// in the report: that it is complete, its output, its warnings and
    /// what became of its macOS metadata.
    fn gone(&mut self, earlier: EntryId) {
        self.ledger.gone.insert(earlier);
        if self.ledger.done.remove(earlier) {
            self.ledger.done_count -= 1;
        }
        for at in self.ledger.warned.remove(&earlier).unwrap_or_default() {
            if let Some(warning) = self.report.warnings.get_mut(at) {
                warning.clear();
            }
        }
        self.outcomes.remove(&earlier);
    }

    /// Take back the counts of what was restored on a file that is gone.
    fn forget_restored(&mut self, restored: Restored) {
        if let Some(counts) = &mut self.report.metadata {
            counts.permissions_restored = counts
                .permissions_restored
                .saturating_sub(u64::from(restored.mode));
            counts.modification_times_restored = counts
                .modification_times_restored
                .saturating_sub(u64::from(restored.time.is_some()));
            counts.files_without_time = counts
                .files_without_time
                .saturating_sub(u64::from(restored.unknown_time));
        }
    }

    /// Read and take the entries until the end of the archive, damage or
    /// a refusal.
    fn walk(&mut self, stream: &mut TarStream, first: Next) -> Result<(), ArchiveError> {
        let mut next = first;
        while let Next::Entry(member) = next {
            self.check()?;
            if self.entry(stream, *member)? == Flow::Stop {
                break;
            }
            next = stream.next()?;
        }
        Ok(())
    }

    /// The folders this pass created, deepest first.
    fn created_folders(&self) -> Vec<String> {
        let mut created: Vec<String> = self
            .nodes
            .values()
            .filter(|node| matches!(node.out, Out::Folder { created: true, .. }))
            .map(|node| node.path.spelling.clone())
            .collect();
        created.sort_by_key(|path| std::cmp::Reverse(path.matches('/').count()));
        created
    }

    /// Take one entry as it arrives.
    fn entry(
        &mut self,
        stream: &mut TarStream,
        member: StreamedMember,
    ) -> Result<Flow, ArchiveError> {
        let StreamedMember {
            mut entry,
            skip,
            hard_link,
            apple_double,
        } = member;
        let id = entry.id;
        self.seen += 1;
        if self.seen > self.limits.stream.max_entries {
            return Err(ArchiveError::LimitExceeded("selected entry count".into()));
        }
        self.publish(ExtractionPhase::Extracting, Some(id));
        self.root.verify(self.identity)?;
        if let Some(name) = planned_name(&entry, TAR_PROVIDER) {
            entry.name.display = name;
        } else {
            self.report.guessed_names.extend(GuessedName::of(&entry));
        }
        if let Some(name) = relative_name(&entry) {
            entry.name.display = name;
            self.relative.insert(id);
        }
        if entry.is_top_folder() {
            return Ok(Flow::Continue);
        }
        let path = entry.name.display.trim_end_matches('/').to_owned();
        // What a hard link names is found before the entry replaces an
        // earlier one: tar links to what was there.
        let link = hard_link.map(|name| {
            let name =
                below_destination(&name, false).map_or(name.clone(), |below| below.into_owned());
            let found = self.link_target(&name);
            (name, found)
        });
        if let Some((name, Found::File)) = &link
            && *name == path
        {
            return self.keep_as_link(&entry, &path);
        }
        // What the entry replaces is removed only once the entry passed
        // its checks; a refused entry, or one the archive is damaged in
        // before anything of it is written, leaves it.
        self.replaced = self.detach(&path, entry.kind == EntryKind::Directory, id);
        let flow = (|| -> Result<Flow, ArchiveError> {
            if let Some(reason) = skip {
                self.commit(id)?;
                self.leave(&entry, reason);
                return Ok(Flow::Continue);
            }
            if let Some((name, found)) = link {
                entry.kind = EntryKind::File;
                return self.hard_link(entry, name, found);
            }
            if entry.kind == EntryKind::File
                && entry.link.is_none()
                && apple_double_describes(&entry.name.display).is_some()
            {
                return self.apple_double(stream, entry, apple_double);
            }
            self.output(entry, Data::Stream(stream))
        })();
        match flow {
            Ok(Flow::Continue) => self.commit(id)?,
            Ok(Flow::Stop) => {
                // The damaged member is no entry, as a listing leaves it out.
                self.uncount(id, &path);
                self.restore();
                // Nor are the folders that only it needed.
                self.unused_folders = true;
            }
            Err(_) => self.restore(),
        }
        flow
    }

    /// Check and write an entry as a planned one is.
    fn output(&mut self, entry: ArchiveEntry, data: Data<'_>) -> Result<Flow, ArchiveError> {
        if let Some(reason) = output_kind(&entry) {
            self.commit(entry.id)?;
            self.leave(&entry, reason);
            self.item_arrived(entry.name.display.trim_end_matches('/'), Item::NotExtracted);
            return Ok(Flow::Continue);
        }
        let companion = self.options.apple_double == AppleDoubleChoice::Keep
            && entry.kind == EntryKind::File
            && entry.link.is_none()
            && apple_double_describes(&entry.name.display).is_some();
        let Some(path) = self.plan(&entry, companion)? else {
            return Ok(Flow::Continue);
        };
        self.commit(entry.id)?;
        match entry.kind {
            EntryKind::Directory => self.directory(entry, &path).map(|()| Flow::Continue),
            EntryKind::Symlink => self.symlink(entry, path).map(|()| Flow::Continue),
            _ => self.file(&entry, &path, data),
        }
    }

    /// Check an output against those before it, count it, and return the path
    /// to write it to. `None` when it is a folder that the destination takes
    /// for another one that has a record: nothing is left to write for it.
    fn plan(
        &mut self,
        entry: &ArchiveEntry,
        companion: bool,
    ) -> Result<Option<String>, ArchiveError> {
        let path = match output_path(entry, self.limits, self.rules, true) {
            Err(ArchiveError::UnsafeEntryPath { .. }) => {
                self.commit(entry.id)?;
                self.leave(entry, SkipReason::UnsafePath);
                self.item_arrived(entry.name.display.trim_end_matches('/'), Item::NotExtracted);
                return Ok(None);
            }
            path => path?,
        };
        let total_bytes = self
            .total_bytes
            .checked_add(entry.size)
            .ok_or_else(|| ArchiveError::LimitExceeded("total extraction size overflow".into()))?;
        if total_bytes > self.limits.stream.max_total_bytes {
            return Err(ArchiveError::LimitExceeded(
                "total extraction output bytes".into(),
            ));
        }
        let Placed { path, again } = self.place(entry, &path, companion)?;
        if again {
            self.commit(entry.id)?;
            self.leave_at(entry, path, SkipReason::Duplicate);
            self.item_arrived(entry.name.display.trim_end_matches('/'), Item::NotExtracted);
            return Ok(None);
        }
        self.total_bytes = total_bytes;
        self.report.entries_planned += 1;
        Ok(Some(path))
    }

    /// Give `entry`, which is at `path` in the archive, a path in the
    /// destination.
    fn place(
        &mut self,
        entry: &ArchiveEntry,
        path: &str,
        companion: bool,
    ) -> Result<Placed, ArchiveError> {
        let (started, limits, cancel) = (self.started, self.limits, self.cancel);
        let leaves = match &self.replaced {
            Some(Replaced {
                by,
                was: Was::Node(node),
                ..
            }) if *by == entry.id => Some(&*node.path.spelling),
            _ => None,
        };
        let arrival = Arrival {
            id: entry.id,
            path,
            directory: entry.kind == EntryKind::Directory,
            companion,
        };
        self.names.place(
            &mut self.nodes,
            arrival,
            &mut Naming {
                rules: self.rules,
                limits,
                plan_bytes: &mut self.plan_bytes,
                disk: self.second_names.then_some(self.root_dir),
                leaves,
                check: &|| check_job(started, limits, cancel),
            },
        )
    }

    /// Take back the plan of an entry that is not written after all. Its
    /// folders stay.
    fn unplan(&mut self, path: &str, size: u64) {
        let key = self.rules.key(path);
        if self
            .nodes
            .get(&key)
            .is_some_and(|node| node.path.spelling == path)
        {
            self.nodes.remove(&key);
        }
        self.total_bytes = self.total_bytes.saturating_sub(size);
        self.report.entries_planned = self.report.entries_planned.saturating_sub(1);
    }

    /// An entry with the path `path` arrived: take what an earlier entry
    /// with that path left out of what the checks of the later one see. A
    /// folder that holds outputs stays as their folder, and an entry other
    /// than a folder then collides with it, as in a plan. A later folder
    /// keeps an earlier empty one. Nothing is removed until [`Self::commit`].
    fn detach(&mut self, path: &str, folder: bool, by: EntryId) -> Option<Replaced> {
        let found = self
            .names
            .entry_of(&self.nodes, self.rules, path)
            .and_then(|key| Some((self.nodes.get(&key)?, key)))
            .map(|(node, key)| {
                // Whether it is a folder, and one this pass created.
                let made = match node.out {
                    Out::Folder { created, .. } => Some(created),
                    _ => None,
                };
                (node.path.owner, made, key)
            });
        if let Some((earlier, made, key)) = found {
            let prefix = format!("{key}/");
            let holds = self
                .nodes
                .range(prefix.clone()..)
                .next()
                .is_some_and(|(child, _)| child.starts_with(&prefix));
            let was = if made.is_some_and(|created| holds || (created && folder)) {
                // It stays as the folder of what is in it; a later folder
                // entry sets its metadata through the same handle.
                let node = &mut self.nodes.get_mut(&key)?.path;
                node.explicit = false;
                let merged_owner = std::mem::take(&mut node.merged_owner);
                Was::Folder { key, merged_owner }
            } else {
                Was::Node(self.nodes.remove(&key)?)
            };
            let same_folder = folder && made.is_some();
            return Some(self.replacing(by, earlier, path, was, same_folder));
        }
        if let Some(other) = self.others.remove(path) {
            let same_folder = folder && other.directory;
            return Some(self.replacing(by, other.id, path, Was::Other(other), same_folder));
        }
        // A member that waits for its item is replaced too.
        let (_, describes) = apple_double_describes(path)?;
        if self
            .apple
            .waiting
            .get(&describes)
            .is_none_or(|waiting| waiting.entry.name.display != path)
        {
            return None;
        }
        let waiting = self.take_waiting(&describes)?;
        let earlier = waiting.entry.id;
        Some(self.replacing(by, earlier, path, Was::Waiting(Box::new(waiting)), false))
    }

    fn replacing(
        &mut self,
        by: EntryId,
        earlier: EntryId,
        path: &str,
        was: Was,
        same_folder: bool,
    ) -> Replaced {
        Replaced {
            by,
            earlier,
            path: path.to_owned(),
            was,
            same_folder,
            describes: self.uncount(earlier, path),
        }
    }

    /// A member with macOS metadata at `path` that is no entry after all,
    /// or that a later entry replaces, no longer counts for its item.
    fn uncount(&mut self, id: EntryId, path: &str) -> Option<String> {
        if !self.apple.counted.remove(id) {
            return None;
        }
        let (_, describes) = apple_double_describes(path)?;
        if let Some(count) = self.apple.describers.get_mut(&describes) {
            *count = count.saturating_sub(1);
        }
        Some(describes)
    }

    /// Put back what [`Self::detach`] took for an entry that replaces
    /// nothing after all.
    fn restore(&mut self) {
        let Some(Replaced {
            earlier,
            path,
            was,
            describes,
            ..
        }) = self.replaced.take()
        else {
            return;
        };
        if let Some(describes) = &describes {
            self.apple.counted.insert(earlier);
            *self.apple.describers.entry(describes.clone()).or_default() += 1;
        }
        match was {
            Was::Folder { key, merged_owner } => {
                if let Some(node) = self.nodes.get_mut(&key) {
                    node.path.explicit = true;
                    node.path.owner = earlier;
                    node.path.merged_owner = merged_owner;
                }
            }
            Was::Node(node) => {
                let key = self.rules.key(&node.path.spelling);
                self.nodes.entry(key).or_insert(node);
            }
            Was::Other(other) => {
                self.others.insert(path, other);
            }
            Was::Waiting(waiting) => {
                if let Some(describes) = describes {
                    self.apple.waiting_bytes += waiting.bytes.len() as u64;
                    self.apple.waiting.insert(describes, *waiting);
                }
            }
        }
    }

    /// Remove what the entry `by` replaces, now that it passed its checks:
    /// from the disk, and from the report, where it is `superseded` unless it is a
    /// folder that comes again.
    fn commit(&mut self, by: EntryId) -> Result<(), ArchiveError> {
        if self
            .replaced
            .as_ref()
            .is_none_or(|replaced| replaced.by != by)
        {
            return Ok(());
        }
        let Some(Replaced {
            earlier,
            path,
            was,
            same_folder,
            ..
        }) = self.replaced.take()
        else {
            return Ok(());
        };
        let mut skip = None;
        match was {
            Was::Other(other) => skip = other.skip,
            Was::Waiting(_) => {}
            Was::Folder { key, .. } => {
                // A later entry sets its own metadata.
                let folder = self.nodes.get(&key).map(|node| node.path.spelling.clone());
                if let Some(folder) = folder {
                    #[cfg_attr(not(windows), allow(unused_variables))]
                    let held = self.folders.remove(&folder);
                    #[cfg(windows)]
                    if let Some(directory) = held.and_then(|folder| folder.directory) {
                        self.pinned.insert(folder, directory);
                    }
                }
                self.report.entries_planned = self.report.entries_planned.saturating_sub(1);
            }
            Was::Node(node) => {
                // What was never planned to be written was not counted.
                let planned = !matches!(node.out, Out::Unresolved);
                self.unused_folders = true;
                self.remove_output(&node.path.spelling, node.out)?;
                self.report.entries_planned = self
                    .report
                    .entries_planned
                    .saturating_sub(u64::from(planned));
            }
        }
        self.gone(earlier);
        if same_folder {
            return Ok(());
        }
        let record = SkippedOutput {
            entry_id: Some(earlier),
            path,
            reason: SkipReason::Superseded,
        };
        match skip.and_then(|at| self.report.skipped.get_mut(at)) {
            Some(skipped) => *skipped = record,
            None => self.report.skipped.push(record),
        }
        Ok(())
    }

    /// Remove what an output that a later entry replaces holds on disk.
    fn remove_output(&mut self, path: &str, out: Out) -> Result<(), ArchiveError> {
        #[cfg_attr(not(windows), allow(unused_variables))]
        let held = self.folders.remove(path);
        match out {
            Out::Folder { created, .. } => {
                // A handle held for it would keep it from being removed.
                #[cfg(windows)]
                {
                    drop(held);
                    self.pinned.remove(path);
                }
                if created {
                    let (parent, name) = split_path(path);
                    open_path(self.root_dir, parent)?.remove_dir(native(name))?;
                    self.report.directories_created =
                        self.report.directories_created.saturating_sub(1);
                    if self
                        .last_folder
                        .as_ref()
                        .is_some_and(|(last, _)| last == path)
                    {
                        self.last_folder = None;
                    }
                }
                self.held_folders.remove(path);
            }
            Out::File {
                identity,
                restored,
                hard_link,
                bytes,
            } => {
                let (parent, name) = split_path(path);
                let directory = open_path(self.root_dir, parent)?;
                identity
                    .check_named(&directory, name)
                    .map_err(|_| ArchiveError::DestinationChanged)?;
                directory.remove_file(native(name))?;
                if hard_link {
                    self.report.links_created = self.report.links_created.saturating_sub(1);
                } else {
                    self.report.files_written = self.report.files_written.saturating_sub(1);
                }
                self.report.bytes_written = self.report.bytes_written.saturating_sub(bytes);
                self.total_bytes = self.total_bytes.saturating_sub(bytes);
                self.forget_restored(restored);
            }
            Out::Deferred(link) => {
                self.deferred.remove(&link);
            }
            Out::Symbolic(_) | Out::Unresolved | Out::Nothing => {}
        }
        Ok(())
    }

    /// Create the folder `path` of the destination and the folders above it
    /// that do not exist yet. Its identity is returned, so that its time and
    /// permissions can be set at the end. With metadata, each is pinned, or it
    /// has none when it could not be.
    fn folder(&mut self, path: &str) -> Result<Option<Identity>, ArchiveError> {
        self.folder_as(path, Usual::of(None, true, self.options))
    }

    /// [`Self::folder`], which gives a new folder at `path` the permissions
    /// of `usual`.
    fn folder_as(&mut self, path: &str, usual: Usual) -> Result<Option<Identity>, ArchiveError> {
        if path.is_empty() {
            return Ok(None);
        }
        match self.node_at(path).map(|node| &node.out) {
            Some(Out::Folder {
                created: true,
                identity,
            }) => return Ok(*identity),
            Some(Out::Folder { created: false, .. }) | None => {}
            // The plan refuses a path below an output that is not a folder.
            Some(_) => return Err(ArchiveError::DestinationChanged),
        }
        let (parent, name) = split_path(path);
        self.folder(parent)?;
        self.check()?;
        let directory = open_path(self.root_dir, parent)?;
        let created = create_output_directory(
            &directory,
            (parent, name),
            (self.options.preserve_metadata, false, usual.to_create()),
            self.homes,
            &mut self.report.warnings,
        )
        .map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                ArchiveError::DestinationChanged
            } else {
                ArchiveError::from(error)
            }
        })?;
        self.report.directories_created += 1;
        let identity = match created {
            CreatedDirectory::Direct => {
                let usual = cfg!(unix) && !self.options.preserve_metadata;
                if self.marker.mark.is_some() || usual {
                    let made = open_search_directory(&directory, name)?;
                    self.marker.directory(&made)?;
                    usual.then(|| folder_identity(&made)).transpose()?
                } else {
                    None
                }
            }
            #[cfg(any(
                target_os = "macos",
                target_os = "linux",
                target_os = "freebsd",
                windows
            ))]
            CreatedDirectory::Pinned(pinned) => {
                self.marker.directory(&pinned)?;
                let identity = folder_identity(&pinned)?;
                #[cfg(windows)]
                self.pinned.insert(path.to_owned(), pinned);
                Some(identity)
            }
            #[cfg(target_os = "macos")]
            CreatedDirectory::PublishedAclFailure(pinned, error) => {
                if self.marker.directory(&pinned).is_err() {
                    self.marker.not_stored = true;
                }
                return Err(error.into());
            }
        };
        self.set_out(
            path,
            Out::Folder {
                created: true,
                identity,
            },
        );
        // A folder entry under `__MACOSX` that waited for this.
        if let Some(entry) = self.held_folders.remove(path) {
            self.folder_written(&entry, path, identity);
        }
        Ok(identity)
    }

    /// The folder entry `entry` is at `path`, which exists.
    fn folder_written(&mut self, entry: &ArchiveEntry, path: &str, identity: Option<Identity>) {
        let metadata = if self.options.preserve_metadata {
            let metadata = ExtractionEntryMetadata::from_entry(entry, self.options.access);
            (metadata.has_restorable_fields()).then_some(FolderEntry::Preserved(metadata))
        } else {
            let usual = Usual::of(Some(entry), true, self.options);
            // One that was made for an entry before this has the
            // permissions of any new folder.
            usual.waits_for_any().then_some(FolderEntry::Usual(usual))
        };
        if let Some(identity) = identity
            && let Some(metadata) = metadata
        {
            self.folders.insert(
                path.to_owned(),
                FolderMetadata {
                    identity,
                    metadata,
                    #[cfg(windows)]
                    directory: self.pinned.remove(path),
                },
            );
        }
        self.listed(entry.id, path);
        self.complete(entry.id);
        let archived = entry.name.display.trim_end_matches('/');
        if self.apple.waiting.contains_key(archived) {
            match open_path(self.root_dir, path) {
                Ok(directory) => self.item_arrived(archived, Item::Folder(&directory)),
                Err(error) => {
                    self.report.warnings.push(format!(
                        "Could not open the folder {path:?} to apply its macOS metadata: {error}."
                    ));
                    self.item_arrived(archived, Item::NotWritten);
                }
            }
        }
    }

    fn directory(&mut self, entry: ArchiveEntry, path: &str) -> Result<(), ArchiveError> {
        let created = matches!(
            self.node_at(path).map(|node| &node.out),
            Some(Out::Folder { created: true, .. })
        );
        // A folder of macOS metadata is made only for what is written in
        // it, as a plan leaves it out.
        if !created && self.options.apple_double != AppleDoubleChoice::Keep && sequestered(path) {
            self.held_folders.insert(path.to_owned(), entry);
            return Ok(());
        }
        let usual = Usual::of(Some(&entry), true, self.options);
        let identity = self.folder_as(path, usual)?;
        self.folder_written(&entry, path, identity);
        Ok(())
    }

    fn symlink(&mut self, entry: ArchiveEntry, path: String) -> Result<(), ArchiveError> {
        let id = entry.id;
        let Some(EntryLink::Symbolic {
            target: Some(text), ..
        }) = &entry.link
        else {
            return Err(ArchiveError::Unsupported(format!(
                "entry {id} is not a link"
            )));
        };
        let text = text.clone();
        let (parent, _) = split_path(&path);
        self.folder(parent)?;
        let depth = parent.split('/').filter(|name| !name.is_empty()).count();
        match Target::check(&text, depth, self.limits.max_path_bytes) {
            Ok(target) => {
                self.set_out(&path, Out::Deferred(id));
                self.item_arrived(&entry.name.display, Item::Link);
                self.deferred.insert(
                    id,
                    Deferred {
                        path,
                        entry,
                        kind: DeferredKind::Symbolic(target),
                    },
                );
            }
            Err(refusal) => {
                self.warn(id, refusal.sentence(&path, Some(&text)));
                self.set_out(&path, Out::Symbolic(text));
                self.item_arrived(&entry.name.display, Item::Link);
                self.skip(id, path, refusal.skip_reason());
                self.complete(id);
            }
        }
        Ok(())
    }

    /// What the name a hard link links to holds now.
    fn link_target(&self, name: &str) -> Found {
        // Only a folder has a slash at the end of its name, so a file with
        // this name can still come.
        match self.others.get(name) {
            Some(other) if other.directory => return Found::Later,
            Some(_) => return Found::Unresolved,
            None => {}
        }
        match self.node(name).map(|node| (node.path.explicit, &node.out)) {
            None | Some((_, Out::Folder { .. })) => Found::Later,
            Some((true, Out::File { .. })) => Found::File,
            Some((true, Out::Deferred(link))) => match self.deferred.get(link) {
                Some(Deferred {
                    kind: DeferredKind::Symbolic(_),
                    entry,
                    ..
                }) => Found::Symbolic(entry.link.clone()),
                Some(Deferred {
                    kind: DeferredKind::HardLink(_),
                    ..
                }) => Found::Later,
                None => Found::Unresolved,
            },
            Some((true, Out::Symbolic(text))) => Found::Symbolic(Some(EntryLink::Symbolic {
                target: Some(text.clone()),
                directory: None,
                junction: false,
            })),
            Some(_) => Found::Unresolved,
        }
    }

    /// A hard link without data, to `name`, which held `found` when the
    /// entry arrived.
    fn hard_link(
        &mut self,
        mut entry: ArchiveEntry,
        name: String,
        found: Found,
    ) -> Result<Flow, ArchiveError> {
        match found {
            Found::File => {
                let Some(path) = self.plan(&entry, false)? else {
                    return Ok(Flow::Continue);
                };
                self.commit(entry.id)?;
                self.link_now(&entry, &path, &name)?;
                Ok(Flow::Continue)
            }
            // A hard link to a symbolic link is that link.
            Found::Symbolic(link) => {
                entry.kind = EntryKind::Symlink;
                entry.link = link;
                self.output(entry, Data::Bytes(Vec::new()))
            }
            Found::Later => {
                let Some(path) = self.plan(&entry, false)? else {
                    return Ok(Flow::Continue);
                };
                self.commit(entry.id)?;
                // Made now, while no later folder can have its name.
                self.folder(split_path(&path).0)?;
                self.set_out(&path, Out::Deferred(entry.id));
                self.item_arrived(&entry.name.display, Item::Link);
                self.deferred.insert(
                    entry.id,
                    Deferred {
                        path,
                        entry,
                        kind: DeferredKind::HardLink(name),
                    },
                );
                Ok(Flow::Continue)
            }
            Found::Unresolved => {
                let archived = entry.name.display.trim_end_matches('/').to_owned();
                // A plan does not know when a link that names nothing was
                // found to do so, and gives each of them a name.
                if check_reach(entry.id, &archived, self.limits).is_ok() {
                    let path = self.place(&entry, &archived, false)?.path;
                    self.commit(entry.id)?;
                    self.set_out(&path, Out::Unresolved);
                    self.skip(
                        entry.id,
                        entry.name.display.clone(),
                        SkipReason::LinkUnresolved,
                    );
                } else {
                    self.commit(entry.id)?;
                    self.leave(&entry, SkipReason::LinkUnresolved);
                }
                self.item_arrived(&archived, Item::NotExtracted);
                Ok(Flow::Continue)
            }
        }
    }

    /// A hard link to its own name keeps the file the earlier entry wrote
    /// there, which holds the data it links to, with the link's metadata.
    fn keep_as_link(&mut self, entry: &ArchiveEntry, archived: &str) -> Result<Flow, ArchiveError> {
        let id = entry.id;
        let path = &*self.written_at(archived);
        let Some(node) = self.node_at_mut(path) else {
            return Err(ArchiveError::DestinationChanged);
        };
        let earlier = node.path.owner;
        node.path.owner = id;
        let Out::File {
            identity,
            hard_link,
            bytes,
            restored: earlier_restored,
        } = node.out
        else {
            return Err(ArchiveError::DestinationChanged);
        };
        // The file is this entry's now: what the earlier one restored on
        // it is set again from this one.
        self.uncount(earlier, archived);
        self.gone(earlier);
        self.forget_restored(earlier_restored);
        self.skip(earlier, archived.to_owned(), SkipReason::Superseded);
        self.warn(
            id,
            format!(
                "Wrote {path:?} as a copy of {archived:?}, not as a hard link: this extraction did not write that file."
            ),
        );
        if hard_link {
            self.report.links_created = self.report.links_created.saturating_sub(1);
            self.report.files_written += 1;
        }
        let from = self.report.warnings.len();
        let mut restored = Restored::default();
        if let Some(metadata) = self
            .options
            .preserve_metadata
            .then(|| ExtractionEntryMetadata::from_entry(entry, self.options.access))
        {
            let (parent, name) = split_path(path);
            let directory = open_path(self.root_dir, parent)?;
            let file = identity
                .open_named(&directory, name)
                .map_err(|_| ArchiveError::DestinationChanged)?;
            let applied = metadata.restore_file(&file, path);
            restored = applied.restored();
            applied.report(self.report);
        }
        self.noted(id, from);
        self.set_out(
            path,
            Out::File {
                identity,
                restored,
                hard_link: false,
                bytes,
            },
        );
        self.listed(id, path);
        self.complete(id);
        Ok(Flow::Continue)
    }

    /// Create the hard link `path` to the file that this extraction wrote for
    /// `source` in the archive, or a copy of it where the file system makes
    /// no link.
    fn link_now(
        &mut self,
        entry: &ArchiveEntry,
        path: &str,
        source: &str,
    ) -> Result<(), ArchiveError> {
        let Some((Out::File { identity, .. }, written)) = self
            .node(source)
            .map(|node| (node.out.clone(), node.path.spelling.clone()))
        else {
            return Err(ArchiveError::DestinationChanged);
        };
        let (source_parent, source_name) = split_path(&written);
        let source_directory = open_path(self.root_dir, source_parent)?;
        identity
            .check_named(&source_directory, source_name)
            .map_err(|_| ArchiveError::DestinationChanged)?;
        let (parent, name) = split_path(path);
        self.folder(parent)?;
        let directory = open_path(self.root_dir, parent)?;
        match source_directory.hard_link(native(source_name), &directory, native(name)) {
            Ok(()) => {
                // The new name must be the written file, not one swapped in
                // for its source name before the link was made.
                identity
                    .check_named(&directory, name)
                    .map_err(|_| ArchiveError::DestinationChanged)?;
                self.set_out(
                    path,
                    Out::File {
                        identity,
                        restored: Restored::default(),
                        hard_link: true,
                        bytes: 0,
                    },
                );
                self.listed(entry.id, path);
                self.report.links_created += 1;
                self.complete(entry.id);
                self.item_arrived(&entry.name.display, Item::Link);
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let path = self.renumber(path)?;
                self.link_now(entry, &path, source)
            }
            Err(error) => {
                self.warn(
                    entry.id,
                    format!(
                        "Wrote {path:?} as a copy of {source:?}: the file system did not create a hard link ({error})."
                    ),
                );
                let file = identity
                    .open_named(&source_directory, source_name)
                    .map_err(|_| ArchiveError::DestinationChanged)?;
                self.file(entry, path, Data::Written(file)).map(drop)
            }
        }
    }

    /// Write a file entry at `path`, with its data from `data`.
    fn file(
        &mut self,
        entry: &ArchiveEntry,
        path: &str,
        data: Data<'_>,
    ) -> Result<Flow, ArchiveError> {
        let id = entry.id;
        let usual = Usual::of(Some(entry), false, self.options);
        let archived = &*entry.name.display;
        let (parent, _) = split_path(path);
        let identity = match &self.last_folder {
            Some((last, identity)) if last == parent => *identity,
            _ => {
                let identity = self.folder(parent)?;
                self.last_folder = Some((parent.to_owned(), identity));
                identity
            }
        };
        let mut path = path.to_owned();
        let (file, cleanup) = loop {
            let (_, name) = split_path(&path);
            let created = (|| -> Result<_, io::Error> {
                if let Some(identity) = identity
                    && let Some(file) =
                        super::create_beneath(self.root_dir, &path, usual.to_create())?
                {
                    return Ok((file, CleanupParent::Recorded(identity)));
                }
                let directory = open_path(self.root_dir, parent).map_err(io::Error::other)?;
                let file = create_file_with_read(&directory, name, true, usual.to_create())?;
                Ok((file, CleanupParent::Open(directory)))
            })();
            match created {
                Ok(created) => break created,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    path = self.renumber(&path)?;
                }
                Err(error) => return Err(error.into()),
            }
        };
        let path = &*path;
        let (_, name) = split_path(path);
        self.report.incomplete = Some(IncompleteExtractionEntry {
            entry_id: id,
            path: path.to_owned(),
            bytes_written: 0,
            replacing: false,
        });
        // Marked before any byte is written, as a file written from an
        // opened archive is.
        self.marker.file(&file, self.display_root, Some(path))?;
        let before = self.report.bytes_written;
        match self.copy(&file, id, data) {
            Ok(()) => {}
            Err(copy @ (Copy::Damaged | Copy::Early(_))) => {
                // The entry is not complete, so it is not an entry, as a
                // listing leaves it out. Only the file just made is removed,
                // and none of its bytes count.
                let identity = Identity::of(&file).map_err(ArchiveError::from)?;
                let directory = cleanup.open(self.root_dir, parent)?;
                identity
                    .check_named(&directory, name)
                    .map_err(|_| ArchiveError::DestinationChanged)?;
                drop(file);
                directory.remove_file(native(name))?;
                self.report.bytes_written = before;
                self.report.incomplete = None;
                self.unplan(path, entry.size);
                return match copy {
                    Copy::Early(error) | Copy::Failed(error) => Err(error),
                    Copy::Damaged => Ok(Flow::Stop),
                };
            }
            Err(Copy::Failed(error)) => return Err(error),
        }
        let bytes = self.report.bytes_written.saturating_sub(before);
        // As for a file written from an opened archive: on a network volume
        // the file is flushed before it counts and before its times are set.
        if self.volume == Volume::Network {
            network_flush::flush(&file).map_err(|error| flush_failed(path, &error))?;
        }
        // Before the mode is restored, which may make the file read-only.
        if self.apple.waiting.contains_key(archived) {
            self.item_arrived(archived, Item::File(&file));
        }
        let from = self.report.warnings.len();
        let (restored, identity) = if let Some(metadata) = self
            .options
            .preserve_metadata
            .then(|| ExtractionEntryMetadata::from_entry(entry, self.options.access))
        {
            let applied = metadata.restore_file(&file, path);
            let state = (applied.restored(), applied.identity);
            applied.report(self.report);
            state
        } else {
            (usual.finish_file(&file), None)
        };
        let out = match identity.map_or_else(|| Identity::of(&file), Ok) {
            Ok(identity) => Out::File {
                identity,
                restored,
                hard_link: false,
                bytes,
            },
            Err(error) => {
                self.report.warnings.push(format!(
                    "Could not identify {path:?} after writing it ({error}), so its hard links and the macOS metadata stored after it are not written."
                ));
                Out::Nothing
            }
        };
        self.noted(id, from);
        self.set_out(path, out);
        self.report.files_written += 1;
        self.listed(id, path);
        self.complete(id);
        self.report.incomplete = None;
        Ok(Flow::Continue)
    }

    /// Copy `data` into `file`, keeping the free-space reserve of the
    /// folder's volume.
    fn copy(&mut self, file: &File, id: EntryId, data: Data<'_>) -> Result<(), Copy> {
        let (started, limits, cancel) = (self.started, self.limits, self.cancel);
        let done = self.ledger.done_count;
        let report = &mut *self.report;
        let progress = &mut *self.progress;
        // Query free space on the actual output volume through the open
        // file, including when a subdirectory is a separate mount.
        let mut writer = file;
        let mut guard = SpaceGuard::new(&mut writer, file);
        let mut taken = |count: u64| {
            report.bytes_written = report.bytes_written.saturating_add(count);
            if let Some(incomplete) = &mut report.incomplete {
                incomplete.bytes_written = incomplete.bytes_written.saturating_add(count);
            }
            progress(ExtractionProgress {
                phase: ExtractionPhase::Extracting,
                completed_entries: done,
                total_entries: 0,
                bytes_written: report.bytes_written,
                total_bytes: 0,
                current_entry: Some(id),
            });
        };
        let write = |guard: &mut dyn io::Write,
                     bytes: &[u8],
                     taken: &mut dyn FnMut(u64)|
         -> Result<(), ArchiveError> {
            check_job(started, limits, cancel)?;
            guard.write_all(bytes)?;
            taken(bytes.len() as u64);
            Ok(())
        };
        match data {
            Data::Stream(stream) => {
                let copied = if stream.has_holes() && holes::kept_in(file) {
                    let shared = file
                        .try_clone()
                        .map_err(|error| Copy::Failed(error.into()))?;
                    let mut sparse = holes::HoleWriter::new(&mut guard, shared);
                    let copied = stream.copy_pieces(&mut |piece| match piece {
                        Piece::Data(bytes) => write(&mut sparse, bytes, &mut taken),
                        Piece::Hole(length) => {
                            check_job(started, limits, cancel)?;
                            sparse.hole(length)?;
                            taken(length);
                            Ok(())
                        }
                    });
                    copied.and_then(|_| Ok(sparse.finish()?))
                } else {
                    stream
                        .copy(&mut |chunk| write(&mut guard, chunk, &mut taken))
                        .map(drop)
                };
                match copied {
                    Ok(()) => Ok(()),
                    Err(_) if stream.damage().is_some() => Err(Copy::Damaged),
                    Err(error) if stream.damaged_early() => Err(Copy::Early(error)),
                    Err(error) => Err(Copy::Failed(error)),
                }
            }
            Data::Bytes(bytes) => write(&mut guard, &bytes, &mut taken).map_err(Copy::Failed),
            Data::Written(mut source) => {
                let mut buffer = vec![0_u8; 64 * 1024];
                loop {
                    let read = match io::Read::read(&mut source, &mut buffer) {
                        Ok(0) => return Ok(()),
                        Ok(read) => read,
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(error) => return Err(Copy::Failed(error.into())),
                    };
                    write(&mut guard, &buffer[..read], &mut taken).map_err(Copy::Failed)?;
                }
            }
        }
    }

    /// Create the links that waited for the files, in archive order.
    fn finish_links(&mut self) -> Result<(), ArchiveError> {
        while let Some((id, item)) = self.deferred.pop_first() {
            self.check()?;
            self.publish(ExtractionPhase::Extracting, Some(id));
            let Deferred { path, entry, kind } = item;
            match kind {
                DeferredKind::Symbolic(target) => {
                    let text = match &entry.link {
                        Some(EntryLink::Symbolic {
                            target: Some(text), ..
                        }) => text.clone(),
                        _ => target.render('/'),
                    };
                    self.create_symlink(&entry, &path, (&target, &text))?;
                }
                DeferredKind::HardLink(name) => match self.terminal(&name) {
                    // Planned when it arrived.
                    Terminal::File(source) => self.link_now(&entry, &path, &source)?,
                    Terminal::Symbolic(text) => {
                        let (parent, _) = split_path(&path);
                        self.folder(parent)?;
                        let depth = parent.split('/').filter(|name| !name.is_empty()).count();
                        match Target::check(&text, depth, self.limits.max_path_bytes) {
                            Ok(target) => {
                                self.create_symlink(&entry, &path, (&target, &text))?;
                            }
                            Err(refusal) => {
                                self.report
                                    .warnings
                                    .push(refusal.sentence(&path, Some(&text)));
                                self.set_out(&path, Out::Symbolic(text));
                                self.skip(entry.id, path, refusal.skip_reason());
                                self.complete(entry.id);
                            }
                        }
                    }
                    Terminal::Unresolved => {
                        self.set_out(&path, Out::Unresolved);
                        self.unused_folders = true;
                        self.skip(
                            entry.id,
                            entry.name.display.clone(),
                            SkipReason::LinkUnresolved,
                        );
                        self.report.entries_planned = self.report.entries_planned.saturating_sub(1);
                    }
                },
            }
        }
        Ok(())
    }

    /// What a hard link to `name` ends at once every entry is known.
    fn terminal(&self, name: &str) -> Terminal {
        let mut name = name.to_owned();
        let mut seen = BTreeSet::new();
        loop {
            match self.node(&name).map(|node| (node.path.explicit, &node.out)) {
                Some((true, Out::File { .. })) => return Terminal::File(name),
                Some((true, Out::Symbolic(text))) => return Terminal::Symbolic(text.clone()),
                Some((true, Out::Deferred(link))) if seen.insert(*link) => {
                    match self.deferred.get(link) {
                        Some(Deferred {
                            kind: DeferredKind::HardLink(next),
                            ..
                        }) => name.clone_from(next),
                        Some(Deferred {
                            kind: DeferredKind::Symbolic(_),
                            entry,
                            ..
                        }) => match &entry.link {
                            Some(EntryLink::Symbolic {
                                target: Some(text), ..
                            }) => return Terminal::Symbolic(text.clone()),
                            _ => return Terminal::Unresolved,
                        },
                        None => return Terminal::Unresolved,
                    }
                }
                _ => return Terminal::Unresolved,
            }
        }
    }

    fn create_symlink(
        &mut self,
        entry: &ArchiveEntry,
        path: &str,
        (target, text): (&Target, &str),
    ) -> Result<(), ArchiveError> {
        let (parent, name) = split_path(path);
        // A target with no names is a folder that holds the link; else what
        // the target is in this extraction, as Windows needs to know.
        let folder = target.is_ancestor()
            || self
                .node_at(&target.resolve(parent))
                .is_some_and(|node| node.path.directory);
        let directory = open_path(self.root_dir, parent)?;
        match create_symlink(&directory, name, target, folder) {
            Ok(()) => {
                self.set_out(path, Out::Symbolic(target.render('/')));
                self.listed(entry.id, path);
                self.report.links_created += 1;
                self.complete(entry.id);
                let named = target.resolve(split_path(&entry.name.display).0);
                let elsewhere = self.names.elsewhere(&self.nodes, self.rules, &named);
                if let Some(written) = elsewhere {
                    self.report.warnings.push(format!(
                        "The link {} leads to {}, which was written as {}.",
                        Quoted(path),
                        Quoted(text),
                        Quoted(&written)
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let path = self.renumber(path)?;
                return self.create_symlink(entry, &path, (target, text));
            }
            Err(error) => {
                let text = target.render('/');
                self.report.warnings.push(format!(
                    "Could not create the link {path:?} to {text:?}: {}. Nothing was written in its place.",
                    refusal_text(&error)
                ));
                self.set_out(path, Out::Nothing);
                self.skip(entry.id, path.to_owned(), SkipReason::LinkNotCreated);
                self.complete(entry.id);
            }
        }
        Ok(())
    }

    /// Remove the folders that were made only for what a later entry
    /// replaced or for a link to nothing, which a plan does not have.
    fn remove_unused_folders(&mut self) -> Result<(), ArchiveError> {
        if !self.unused_folders {
            return Ok(());
        }
        let written = |node: &Node| node.path.explicit && !matches!(node.out, Out::Unresolved);
        let mut used = HashSet::new();
        for node in self.nodes.values().filter(|node| written(node)) {
            for (end, _) in node.path.spelling.rmatch_indices('/') {
                if !used.insert(&node.path.spelling[..end]) {
                    break;
                }
            }
        }
        let unused: Vec<String> = self
            .created_folders()
            .into_iter()
            .filter(|path| {
                !used.contains(&**path) && self.node_at(path).is_some_and(|node| !written(node))
            })
            .collect();
        for path in unused {
            self.check()?;
            #[cfg(windows)]
            {
                self.folders.remove(&path);
                self.pinned.remove(&path);
            }
            let (parent, name) = split_path(&path);
            // It stays when something else was put into it.
            if open_path(self.root_dir, parent)?
                .remove_dir(native(name))
                .is_ok()
            {
                self.nodes.remove(&self.rules.key(&path));
                self.report.directories_created = self.report.directories_created.saturating_sub(1);
            }
        }
        Ok(())
    }

    /// Set the metadata of the folder entries, deepest first, after their
    /// contents, each reopened and checked to be the folder created.
    fn finish_folders(&mut self) -> Result<(), ArchiveError> {
        let mut folders: Vec<_> = self.folders.drain().collect();
        folders.sort_by(|(left, _), (right, _)| {
            let depth = |path: &str| path.matches('/').count();
            depth(right).cmp(&depth(left)).then_with(|| right.cmp(left))
        });
        for (path, folder) in folders {
            self.check()?;
            let directory =
                open_path(self.root_dir, &path).map_err(|_| ArchiveError::DestinationChanged)?;
            if folder_identity(&directory)? != folder.identity {
                return Err(ArchiveError::DestinationChanged);
            }
            #[cfg(windows)]
            let directory = folder.directory.unwrap_or(directory);
            match folder.metadata {
                FolderEntry::Preserved(metadata) => metadata
                    .restore_directory(&directory, &path)
                    .report(self.report),
                #[cfg(unix)]
                FolderEntry::Usual(usual) => usual.finish_directory(&directory),
                #[cfg(not(unix))]
                FolderEntry::Usual(_) => {}
            }
        }
        Ok(())
    }

    /// Make the folder entries under `__MACOSX` that waited and hold no
    /// applied or left-out member; leave out the others, as a plan does.
    fn finish_held_folders(&mut self) -> Result<(), ArchiveError> {
        while let Some((path, entry)) = self.held_folders.pop_first() {
            self.check()?;
            let prefix = format!("{}/", entry.name.display.trim_end_matches('/'));
            let held = self
                .apple
                .held
                .range(prefix.clone()..)
                .next()
                .is_some_and(|member| member.starts_with(&prefix));
            if held {
                self.unplan(&path, 0);
                self.skip(entry.id, path, SkipReason::MacMetadataFolder);
            } else {
                let usual = Usual::of(Some(&entry), true, self.options);
                let identity = self.folder_as(&path, usual)?;
                self.folder_written(&entry, &path, identity);
            }
        }
        Ok(())
    }
}

// macOS metadata.
impl Writer<'_, '_> {
    /// A member named like an AppleDouble file, as the choice says: Keep
    /// writes it as a file, except `._.`; Apply and Skip pair what holds
    /// only metadata with its item. Anything else is written as a file.
    /// Only a `plain` file is read for metadata, as a listing reads it.
    fn apple_double(
        &mut self,
        stream: &mut TarStream,
        entry: ArchiveEntry,
        plain: bool,
    ) -> Result<Flow, ArchiveError> {
        let Some((_, describes)) = apple_double_describes(&entry.name.display) else {
            return self.output(entry, Data::Stream(stream));
        };
        // Every member named for a path counts, whatever it holds, as an
        // opened archive pairs them.
        let count = self.apple.describers.entry(describes.clone()).or_default();
        *count += 1;
        let ambiguous = *count > 1;
        self.apple.counted.insert(entry.id);
        if !plain || entry.size > format::MAX_BYTES {
            if ambiguous && self.unpair(&describes)? == Flow::Stop {
                return Ok(Flow::Stop);
            }
            return self.output(entry, Data::Stream(stream));
        }
        let keep = self.options.apple_double == AppleDoubleChoice::Keep;
        let mut bytes = Vec::new();
        let (started, limits, cancel) = (self.started, self.limits, self.cancel);
        let read = stream.copy(&mut |chunk| {
            check_job(started, limits, cancel)?;
            if (bytes.len() + chunk.len()) as u64 > format::MAX_BYTES {
                return Err(ArchiveError::InvalidArchive(
                    "the AppleDouble member is longer than its recorded size".into(),
                ));
            }
            bytes.extend_from_slice(chunk);
            Ok(())
        });
        match read {
            Ok(_) => {}
            // A damaged member is no entry: one waiting for the item stays.
            Err(_) if stream.damage().is_some() => return Ok(Flow::Stop),
            Err(error) => return Err(error),
        }
        if ambiguous && self.unpair(&describes)? == Flow::Stop {
            return Ok(Flow::Stop);
        }
        if !matches!(classify(&bytes), AppleDoubleContent::Metadata { .. }) {
            return self.output(entry, Data::Bytes(bytes));
        }
        if keep && !folder_metadata(&entry.name.display) {
            // Written as a file; the report pairs it at the end.
            self.apple
                .kept
                .push((entry.id, entry.name.display.clone(), describes));
            return self.output(entry, Data::Bytes(bytes));
        }
        let reached = validated_apple_double_path(&entry, self.limits, true);
        self.commit(entry.id)?;
        if reached.is_err() {
            self.leave(&entry, SkipReason::UnsafePath);
            return Ok(Flow::Continue);
        }
        if keep {
            // `._.` is never written: left out when it describes a folder
            // of the archive, which is known at the end. A later member
            // with its name replaces it.
            self.others.insert(
                entry.name.display.clone(),
                Other {
                    id: entry.id,
                    directory: false,
                    skip: None,
                },
            );
            self.apple.trailing.push((entry, describes));
            return Ok(Flow::Continue);
        }
        let (id, from) = (entry.id, self.report.warnings.len());
        let flow = self.pair(entry, describes, bytes, ambiguous);
        self.noted(id, from);
        flow
    }

    /// A second member for the item `describes` arrived: the member
    /// waiting for it is no longer paired with it, and is written as a file.
    fn unpair(&mut self, describes: &str) -> Result<Flow, ArchiveError> {
        match self.take_waiting(describes) {
            Some(waiting) => self.output(waiting.entry, Data::Bytes(waiting.bytes)),
            None => Ok(Flow::Continue),
        }
    }

    /// Apply or leave out the metadata `bytes` of the member `entry` for
    /// its item, or keep it until the item comes.
    fn pair(
        &mut self,
        entry: ArchiveEntry,
        describes: String,
        bytes: Vec<u8>,
        ambiguous: bool,
    ) -> Result<Flow, ArchiveError> {
        if ambiguous {
            // More than one member describes the item: none is paired.
            return self.output(entry, Data::Bytes(bytes));
        }
        if describes.is_empty() {
            // The folder the archive was made from: the new destination.
            let result = self.set(&bytes, Item::Folder(self.root_dir));
            self.consumed(&entry, "", result);
            return Ok(Flow::Continue);
        }
        if self.others.contains_key(&describes) {
            let result = self.set(&bytes, Item::NotExtracted);
            self.consumed(&entry, &describes, result);
            return Ok(Flow::Continue);
        }
        let item = self
            .node(&describes)
            .filter(|node| node.path.explicit)
            .map(|node| node.out.clone());
        let written = self.written_at(&describes);
        match item {
            Some(Out::File {
                identity,
                restored,
                hard_link: false,
                ..
            }) => {
                let result = self.reopen_and_apply(&written, identity, restored, &bytes);
                self.consumed(&entry, &written, result);
            }
            Some(Out::Folder {
                created: true,
                identity,
            }) => {
                let result = match open_path(self.root_dir, &written) {
                    Ok(directory)
                        if identity.is_none_or(|identity| {
                            folder_identity(&directory).is_ok_and(|found| found == identity)
                        }) =>
                    {
                        self.set(&bytes, Item::Folder(&directory))
                    }
                    _ => {
                        self.report.warnings.push(format!(
                            "The macOS metadata in {:?} was not applied: {written:?} changed after it was written.",
                            entry.name.display
                        ));
                        Err(AppleDoubleSkip::NotWritten)
                    }
                };
                self.consumed(&entry, &written, result);
            }
            Some(Out::File { .. } | Out::Deferred(_) | Out::Symbolic(_)) => {
                let result = self.set(&bytes, Item::Link);
                self.consumed(&entry, &written, result);
            }
            Some(Out::Unresolved) => {
                let result = self.set(&bytes, Item::NotExtracted);
                self.consumed(&entry, &describes, result);
            }
            Some(Out::Nothing) => {
                let result = self.set(&bytes, Item::NotWritten);
                self.consumed(&entry, &written, result);
            }
            // An explicit folder not made yet, an implicit one or nothing.
            Some(Out::Folder { created: false, .. }) | None => {
                let size = bytes.len() as u64;
                if self.apple.waiting_bytes.saturating_add(size) > MAX_WAITING_BYTES {
                    self.warn(
                        entry.id,
                        format!(
                            "Wrote {:?} as a file: more macOS metadata waited for its items than an extraction holds.",
                            entry.name.display
                        ),
                    );
                    return self.output(entry, Data::Bytes(bytes));
                }
                self.apple.waiting_bytes += size;
                self.apple
                    .waiting
                    .insert(describes, Waiting { entry, bytes });
            }
        }
        Ok(Flow::Continue)
    }

    fn take_waiting(&mut self, describes: &str) -> Option<Waiting> {
        let waiting = self.apple.waiting.remove(describes)?;
        self.apple.waiting_bytes = self
            .apple
            .waiting_bytes
            .saturating_sub(waiting.bytes.len() as u64);
        Some(waiting)
    }

    /// What the choice does with metadata `bytes` for `item`.
    fn set(&self, bytes: &[u8], item: Item<'_>) -> Applied {
        if self.options.apple_double != AppleDoubleChoice::Apply {
            return Err(AppleDoubleSkip::LeftOut);
        }
        match item {
            Item::File(file) => set_on(file, bytes, false).ok_or(AppleDoubleSkip::Malformed),
            Item::Folder(directory) => {
                set_on(directory, bytes, true).ok_or(AppleDoubleSkip::Malformed)
            }
            Item::NotWritten => Err(AppleDoubleSkip::NotWritten),
            Item::Link => Err(AppleDoubleSkip::NotAFileOrFolder),
            Item::NotExtracted => Err(AppleDoubleSkip::NotExtracted),
        }
    }

    /// Record what became of a member that is not written as a file.
    fn consumed(&mut self, entry: &ArchiveEntry, describes: &str, result: Applied) {
        if sequestered(&entry.name.display) {
            self.apple.held.insert(entry.name.display.clone());
        }
        self.others.insert(
            entry.name.display.clone(),
            Other {
                id: entry.id,
                directory: false,
                skip: None,
            },
        );
        self.outcomes.insert(
            entry.id,
            AppleDoubleOutcome {
                entry_id: entry.id,
                path: entry.name.display.clone(),
                describes: describes.to_owned(),
                result: match result {
                    Ok((applied, not_applied)) => AppleDoubleResult::Applied {
                        applied,
                        not_applied,
                    },
                    Err(reason) => AppleDoubleResult::Skipped { reason },
                },
            },
        );
    }

    /// The item at `path` in the archive arrived: the member waiting for it,
    /// if any, is applied to it or left out.
    fn item_arrived(&mut self, path: &str, item: Item<'_>) {
        let Some(waiting) = self.take_waiting(path) else {
            return;
        };
        let result = self.set(&waiting.bytes, item);
        self.consumed(&waiting.entry, &self.written_at(path), result);
    }

    /// Apply `bytes` to the file at `path` written earlier, reopened
    /// without following links and checked to be the file written. The
    /// file keeps the mode and time restored on it, as far as they can be
    /// put back.
    fn reopen_and_apply(
        &mut self,
        path: &str,
        identity: Identity,
        restored: Restored,
        bytes: &[u8],
    ) -> Applied {
        if self.options.apple_double != AppleDoubleChoice::Apply {
            return Err(AppleDoubleSkip::LeftOut);
        }
        let (parent, name) = split_path(path);
        let file = open_path(self.root_dir, parent)
            .map_err(io::Error::other)
            .and_then(|directory| identity.open_named(&directory, name));
        let file = match file {
            Ok(file) => file,
            Err(error) => {
                self.report.warnings.push(format!(
                    "The macOS metadata for {path:?} was not applied: it changed after it was written ({error})."
                ));
                return Err(AppleDoubleSkip::NotWritten);
            }
        };
        let (result, mode) = with_owner_write(&file, || set_on(&file, bytes, false));
        // Setting a resource fork sets the modification time to now.
        let time = restored.time.map(|time| restore_time(&file, time));
        let warn = |field: &str, error: io::Error| {
            format!(
                "Could not restore {field} for {path:?} after applying its macOS metadata: {error}"
            )
        };
        let mut kept = restored;
        if let Err(error) = mode {
            self.report.warnings.push(warn("permissions", error));
            if restored.mode
                && let Some(counts) = &mut self.report.metadata
            {
                counts.permissions_restored = counts.permissions_restored.saturating_sub(1);
            }
            kept.mode = false;
        }
        if let Some(Err(error)) = time {
            self.report.warnings.push(warn("modification time", error));
            if let Some(counts) = &mut self.report.metadata {
                counts.modification_times_restored =
                    counts.modification_times_restored.saturating_sub(1);
            }
            kept.time = None;
        }
        if let Some(Node {
            out: Out::File { restored, .. },
            ..
        }) = self.node_at_mut(path)
        {
            *restored = kept;
        }
        result.ok_or(AppleDoubleSkip::Malformed)
    }

    /// Whether exactly one member describes `describes` and the archive
    /// has that item: the folder it was made from, or an entry.
    fn pairs(&self, describes: &str, members: u32) -> bool {
        members == 1
            && (describes.is_empty()
                || self.node(describes).is_some_and(|node| node.path.explicit)
                || self.others.contains_key(describes)
                || self.held_folders.contains_key(describes))
    }

    /// Settle the members still waiting once every entry is known: one
    /// whose item never came describes nothing and is written as a file,
    /// as a plan writes it; a `._.` that Keep holds is left out when it
    /// describes a folder of the archive, and refused otherwise.
    fn finish_apple_double(&mut self) -> Result<(), ArchiveError> {
        let mut waiting: Vec<Waiting> = self.apple.waiting.drain().map(|(_, item)| item).collect();
        self.apple.waiting_bytes = 0;
        waiting.sort_by_key(|item| item.entry.id);
        for item in waiting {
            self.check()?;
            self.output(item.entry, Data::Bytes(item.bytes))?;
        }
        for (entry, describes) in std::mem::take(&mut self.apple.trailing) {
            self.check()?;
            if self.ledger.gone.contains(entry.id) {
                continue;
            }
            let members = self.apple.describers.get(&describes).copied().unwrap_or(0);
            if self.pairs(&describes, members) {
                self.outcomes.insert(
                    entry.id,
                    AppleDoubleOutcome {
                        entry_id: entry.id,
                        path: entry.name.display.clone(),
                        describes,
                        result: AppleDoubleResult::Skipped {
                            reason: AppleDoubleSkip::TrailingDot,
                        },
                    },
                );
            } else {
                // The path policy refuses the name.
                output_path(&entry, self.limits, self.rules, true)?;
            }
        }
        // The members with metadata that Keep wrote, paired as a plan
        // pairs them.
        let kept = std::mem::take(&mut self.apple.kept);
        for (id, path, describes) in kept {
            let members = self.apple.describers.get(&describes).copied().unwrap_or(0);
            if self.ledger.gone.contains(id) || !self.pairs(&describes, members) {
                continue;
            }
            let written = self.ledger.done.contains(id);
            self.outcomes.insert(
                id,
                AppleDoubleOutcome {
                    entry_id: id,
                    path: path.clone(),
                    describes: self.written_at(&describes),
                    result: if written {
                        AppleDoubleResult::Kept {
                            written: self.written_at(&path),
                        }
                    } else {
                        AppleDoubleResult::Skipped {
                            reason: AppleDoubleSkip::FileNotWritten,
                        }
                    },
                },
            );
        }
        Ok(())
    }
}

/// Whether `path` is the folder of Finder's sequestered metadata or in it.
fn sequestered(path: &str) -> bool {
    path == SEQUESTERED_FOLDER
        || path
            .strip_prefix(SEQUESTERED_FOLDER)
            .is_some_and(|rest| rest.starts_with('/'))
}
