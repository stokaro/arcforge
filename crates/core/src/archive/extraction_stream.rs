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
//! earlier one and as the plan of an opened TAR keeps only the later one.
//! What differs is when a check fails: as the entry arrives, with the
//! entries before it written, instead of before anything is written. The
//! space needed is not known before the end, so it is not checked before
//! writing; the free-space reserve still stops a write.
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

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{self, Write as _};
use std::path::Path;
use std::time::Instant;

use cap_std::fs::{Dir, File};

use super::super::apple_double::{self as format, NotAppliedMetadata};
use super::super::apple_double_index::{apple_double_describes, classify};
use super::super::registry::{builtin_registry, snapshot_id};
use super::super::source::{OpenRequest, Route, SplitName};
use super::super::tar::streaming::{Next, StreamedMember, TarStream};
use super::super::tar::{TAR_PROVIDER, extraction_metadata_policy};
use super::apple_double::{MAX_WAITING_BYTES, folder_identity, set_on};
use super::links::{Identity, Target, create_symlink, refusal_text};
use super::metadata::{Restored, restore_time, with_owner_write};
use super::{
    AppleDoubleChoice, AppleDoubleContent, AppleDoubleOutcome, AppleDoubleSkip, ArchiveEntry,
    ArchiveError, CancellationToken, CreatedDirectory, DestinationParent, DownloadMarkOutcome,
    EXTRACTED_MARK_NOT_KEPT, EntryId, EntryKind, EntryLink, ExtractionEntryMetadata,
    ExtractionLimits, ExtractionMetadataReport, ExtractionOptions, ExtractionPhase,
    ExtractionProgress, ExtractionReport, ExtractionStatus, IncompleteExtractionEntry, Marker,
    NameState, PathNode, Placement, Root, SEQUESTERED_FOLDER, SkipReason, SkippedOutput,
    SpaceGuard, StageHomes, Volume, add_output, check_job, check_options, checking, conflict_error,
    create_file_with_read, create_output_directory, flush_failed, folder_metadata, network_flush,
    open_path, open_search_directory, output_kind, output_path, portable_collision_key,
    private_directory_builder, require_absent_extraction_target, split_path,
    validated_apple_double_path,
};
use crate::archive::AppleDoubleResult;

/// What [`extract_archive_streaming`] did.
#[derive(Debug)]
pub enum StreamedExtraction {
    /// The archive was extracted as it was read.
    Extracted(Box<StreamedReport>),
    /// Streaming does not apply, for the reason given, and nothing was
    /// written. Open the archive and extract it as usual.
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
fn options_refuse(options: &ExtractionOptions) -> Option<&'static str> {
    if options.placement != Placement::NewDirectory {
        Some("the extraction writes into an existing folder")
    } else if options.flatten {
        Some("a flat extraction names its files from every entry")
    } else if options.skip_empty_folders {
        Some("leaving out empty folders needs every entry first")
    } else if !options.choices.is_empty() {
        Some("choices for single paths belong to a reviewed plan")
    } else {
        None
    }
}

/// Extract every entry of the archive at `path` into the new folder
/// `destination` as the archive is read, when `request` opens the file as
/// a TAR, raw or compressed, and `options` place every entry in a new
/// folder as the archive names it. A compressed TAR is decoded once.
///
/// [`StreamedExtraction::NotStreamed`] says that streaming does not apply.
/// `Err` means that nothing was written, as for
/// [`super::extract_archive_with`]. Once the destination is created, every
/// outcome is a report: a refused entry, an error or a cancel leaves the
/// entries before it written, as a failed extraction from an opened
/// archive leaves what it wrote. Damage after complete entries ends the
/// pass as it ends a listing, with those entries; a warning says where.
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
    if SplitName::parse(path).is_some() {
        return Ok(StreamedExtraction::NotStreamed(
            "a numbered part may belong to a split archive",
        ));
    }
    request
        .policy
        .validate()
        .map_err(ArchiveError::Unsupported)?;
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
    stream_tar(
        path,
        request,
        destination,
        options,
        (limits, cancel),
        progress,
    )
    .map(|report| StreamedExtraction::Extracted(Box::new(report)))
}

fn stream_tar(
    path: &Path,
    request: &OpenRequest<'_>,
    destination: &Path,
    options: &ExtractionOptions,
    (limits, cancel): (&ExtractionLimits, &CancellationToken),
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<StreamedReport, ArchiveError> {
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
        .create_dir_with(&target.leaf, &private_directory_builder())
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
        outputs: Vec::new(),
        skipped: Vec::new(),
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
    let mut ended = None;
    let operation = (|| -> Result<(), ArchiveError> {
        let mut identity = None;
        let root_dir = root.open(&mut identity)?;
        marker.directory(&root_dir)?;
        let mut writer = Writer {
            options,
            limits,
            cancel,
            started,
            root: &root,
            identity,
            root_dir: &root_dir,
            display_root: &display_root,
            volume: Volume::of(&root_dir, &display_root),
            homes: &homes,
            marker: &mut marker,
            report: &mut report,
            progress: &mut *progress,
            outcomes: &mut outcomes,
            nodes: BTreeMap::new(),
            plan_bytes: 0,
            total_bytes: 0,
            seen: 0,
            last_folder: None,
            others: HashMap::new(),
            deferred: BTreeMap::new(),
            folders: HashMap::new(),
            held_folders: BTreeMap::new(),
            #[cfg(windows)]
            pinned: HashMap::new(),
            apple: Apple::default(),
        };
        let mut next = first;
        while let Next::Entry(member) = next {
            writer.check()?;
            if writer.entry(&mut stream, *member)? == Flow::Stop {
                break;
            }
            next = stream.next()?;
        }
        writer.check()?;
        writer.finish_links()?;
        writer.finish_apple_double()?;
        writer.finish_held_folders()?;
        writer.check()?;
        writer.publish(ExtractionPhase::Finalizing, None);
        let pass = stream.finish()?;
        if let Some((offset, reason)) = &pass.damage {
            writer.report.warnings.push(format!(
                "The archive is damaged at byte {offset}: {reason}. The entries before it were extracted."
            ));
        }
        root.verify(writer.identity.as_ref())?;
        writer.finish_folders()?;
        ended = Some(pass);
        Ok(())
    })();
    report.warnings.extend(homes.take_warnings());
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
    Ok(StreamedReport {
        snapshot_id,
        metadata_revision,
        report,
        bytes_read,
        tar_bytes,
    })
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
        /// on it later.
        restored: Restored,
        hard_link: bool,
    },
    /// A link created after the files.
    Deferred(EntryId),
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
    metadata: ExtractionEntryMetadata,
    /// The handle the folder was made with, on Windows.
    #[cfg(windows)]
    directory: Option<Dir>,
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
}

struct Writer<'w, 'm> {
    options: &'w ExtractionOptions,
    limits: &'w ExtractionLimits,
    cancel: &'w CancellationToken,
    started: Instant,
    root: &'w Root,
    identity: Option<same_file::Handle>,
    root_dir: &'w Dir,
    display_root: &'w Path,
    volume: Volume,
    homes: &'w StageHomes,
    marker: &'w mut Marker<'m>,
    report: &'w mut ExtractionReport,
    progress: &'w mut dyn FnMut(ExtractionProgress),
    outcomes: &'w mut BTreeMap<EntryId, AppleDoubleOutcome>,
    nodes: BTreeMap<String, Node>,
    plan_bytes: usize,
    total_bytes: u64,
    /// Entries read, skipped ones included.
    seen: u64,
    /// The folder the last file went into, known to exist.
    last_folder: Option<String>,
    /// Entries that have no output path, such as skipped ones, by path.
    others: HashMap<String, EntryId>,
    deferred: BTreeMap<EntryId, Deferred>,
    folders: HashMap<String, FolderMetadata>,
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
            completed_entries: self.report.completed_entries.len() as u64,
            total_entries: 0,
            bytes_written: self.report.bytes_written,
            total_bytes: 0,
            current_entry: current,
        });
    }

    /// The node with exactly the spelling `path`.
    fn node(&self, path: &str) -> Option<&Node> {
        self.nodes
            .get(&portable_collision_key(path))
            .filter(|node| node.path.spelling == path)
    }

    fn node_mut(&mut self, path: &str) -> Option<&mut Node> {
        self.nodes
            .get_mut(&portable_collision_key(path))
            .filter(|node| node.path.spelling == path)
    }

    fn set_out(&mut self, path: &str, out: Out) {
        if let Some(node) = self.node_mut(path) {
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
        self.others.insert(
            entry.name.display.trim_end_matches('/').to_owned(),
            entry.id,
        );
        self.skip(entry.id, entry.name.display.clone(), reason);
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
        self.root.verify(self.identity.as_ref())?;
        if entry.name.state != NameState::Resolved {
            return Err(ArchiveError::FilenameEncodingRequired(vec![id]));
        }
        let path = entry.name.display.trim_end_matches('/').to_owned();
        // What a hard link names is found before the entry replaces an
        // earlier one: tar links to what was there.
        let link = hard_link.map(|name| {
            let found = self.link_target(&name);
            (name, found)
        });
        if let Some((name, Found::File)) = &link
            && *name == path
        {
            return self.keep_as_link(&entry, &path);
        }
        self.supersede(&path, entry.kind == EntryKind::Directory)?;
        if let Some(reason) = skip {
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
    }

    /// Check and write an entry as a planned one is.
    fn output(&mut self, entry: ArchiveEntry, data: Data<'_>) -> Result<Flow, ArchiveError> {
        if let Some(reason) = output_kind(&entry)? {
            self.leave(&entry, reason);
            self.item_arrived(entry.name.display.trim_end_matches('/'), Item::NotExtracted);
            return Ok(Flow::Continue);
        }
        let path = output_path(&entry, self.limits)?;
        self.plan(&entry, &path)?;
        match entry.kind {
            EntryKind::Directory => self.directory(entry, &path).map(|()| Flow::Continue),
            EntryKind::Symlink => self.symlink(entry, path).map(|()| Flow::Continue),
            _ => self.file(&entry, &path, data),
        }
    }

    /// Count an output and check it against the outputs before it.
    fn plan(&mut self, entry: &ArchiveEntry, path: &str) -> Result<(), ArchiveError> {
        self.total_bytes = self
            .total_bytes
            .checked_add(entry.size)
            .ok_or_else(|| ArchiveError::LimitExceeded("total extraction size overflow".into()))?;
        if self.total_bytes > self.limits.stream.max_total_bytes {
            return Err(ArchiveError::LimitExceeded(
                "total extraction output bytes".into(),
            ));
        }
        let (started, limits, cancel) = (self.started, self.limits, self.cancel);
        add_output(
            &mut self.nodes,
            (path, entry.kind == EntryKind::Directory, entry.id),
            limits,
            &mut self.plan_bytes,
            || check_job(started, limits, cancel),
        )?;
        self.report.entries_planned += 1;
        Ok(())
    }

    /// Take back the plan of an entry that is not written after all. Its
    /// folders stay.
    fn unplan(&mut self, path: &str, size: u64) {
        let key = portable_collision_key(path);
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

    /// An entry with the path `path` arrived: what an earlier entry with
    /// that path left is replaced by it. A folder that holds outputs stays
    /// as their folder, and an entry other than a folder then collides with
    /// it, as in a plan. A later folder keeps an earlier empty one.
    fn supersede(&mut self, path: &str, folder: bool) -> Result<(), ArchiveError> {
        let key = portable_collision_key(path);
        let found = self
            .nodes
            .get(&key)
            .filter(|node| node.path.explicit && node.path.spelling == path)
            .map(|node| (node.path.owner, node.out.clone()));
        let Some((earlier, out)) = found else {
            if let Some(earlier) = self.others.remove(path) {
                self.report
                    .skipped
                    .retain(|skipped| skipped.entry_id != Some(earlier));
                self.skip(earlier, path.to_owned(), SkipReason::Superseded);
            }
            // A member that waits for its item is replaced too.
            let waiting = self
                .apple
                .waiting
                .iter()
                .find(|(_, waiting)| waiting.entry.name.display == path)
                .map(|(describes, _)| describes.clone());
            if let Some(describes) = waiting
                && let Some(waiting) = self.take_waiting(&describes)
            {
                if let Some(count) = self.apple.describers.get_mut(&describes) {
                    *count = count.saturating_sub(1);
                }
                self.skip(waiting.entry.id, path.to_owned(), SkipReason::Superseded);
            }
            return Ok(());
        };
        // A later entry sets its own metadata.
        #[cfg_attr(not(windows), allow(unused_variables))]
        let held = self.folders.remove(path);
        let prefix = format!("{key}/");
        let holds = self
            .nodes
            .range(prefix.clone()..)
            .next()
            .is_some_and(|(child, _)| child.starts_with(&prefix));
        match out {
            Out::Folder { created, .. } if holds || (created && folder) => {
                // It stays as the folder of what is in it; a later folder
                // entry sets its metadata through the same handle.
                #[cfg(windows)]
                if let Some(directory) = held.and_then(|folder| folder.directory) {
                    self.pinned.insert(path.to_owned(), directory);
                }
                if let Some(node) = self.nodes.get_mut(&key) {
                    node.path.explicit = false;
                }
            }
            Out::Folder { created, .. } => {
                // A handle held for it would keep it from being removed.
                #[cfg(windows)]
                {
                    drop(held);
                    self.pinned.remove(path);
                }
                if created {
                    let (parent, name) = split_path(path);
                    open_path(self.root_dir, parent)?.remove_dir(name)?;
                    self.report.directories_created =
                        self.report.directories_created.saturating_sub(1);
                    if self.last_folder.as_deref() == Some(path) {
                        self.last_folder = None;
                    }
                }
                self.nodes.remove(&key);
                self.held_folders.remove(path);
            }
            Out::File {
                identity,
                hard_link,
                ..
            } => {
                let (parent, name) = split_path(path);
                let directory = open_path(self.root_dir, parent)?;
                identity
                    .check_named(&directory, name)
                    .map_err(|_| ArchiveError::DestinationChanged)?;
                directory.remove_file(name)?;
                self.nodes.remove(&key);
                if hard_link {
                    self.report.links_created = self.report.links_created.saturating_sub(1);
                } else {
                    self.report.files_written = self.report.files_written.saturating_sub(1);
                }
            }
            Out::Deferred(link) => {
                self.deferred.remove(&link);
                self.nodes.remove(&key);
            }
            Out::Symbolic(_) | Out::Nothing => {
                self.nodes.remove(&key);
            }
        }
        self.report.entries_planned = self.report.entries_planned.saturating_sub(1);
        self.report
            .completed_entries
            .retain(|&done| done != earlier);
        self.report.outputs.retain(|output| output != path);
        self.report
            .skipped
            .retain(|skipped| skipped.entry_id != Some(earlier));
        self.skip(earlier, path.to_owned(), SkipReason::Superseded);
        Ok(())
    }

    /// Create the folder `path` and the folders above it that do not exist
    /// yet. With metadata, each is pinned, so that its time and permissions
    /// can be set at the end; its identity is returned.
    fn folder(&mut self, path: &str) -> Result<Option<Identity>, ArchiveError> {
        if path.is_empty() {
            return Ok(None);
        }
        match self.node(path).map(|node| &node.out) {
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
            (self.options.preserve_metadata, false),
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
                if self.marker.mark.is_some() {
                    self.marker
                        .directory(&open_search_directory(&directory, name)?)?;
                }
                None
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
        if let Some(identity) = identity
            && let Some(metadata) = self
                .options
                .preserve_metadata
                .then(|| ExtractionEntryMetadata::from_entry(entry))
                .filter(|metadata| metadata.has_restorable_fields())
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
        self.report.outputs.push(path.to_owned());
        self.report.completed_entries.push(entry.id);
        if self.apple.waiting.contains_key(path) {
            match open_path(self.root_dir, path) {
                Ok(directory) => self.item_arrived(path, Item::Folder(&directory)),
                Err(error) => {
                    self.report.warnings.push(format!(
                        "Could not open the folder {path:?} to apply its macOS metadata: {error}."
                    ));
                    self.item_arrived(path, Item::NotWritten);
                }
            }
        }
    }

    fn directory(&mut self, entry: ArchiveEntry, path: &str) -> Result<(), ArchiveError> {
        let created = matches!(
            self.node(path).map(|node| &node.out),
            Some(Out::Folder { created: true, .. })
        );
        // A folder of macOS metadata is made only for what is written in
        // it, as a plan leaves it out.
        if !created && self.options.apple_double != AppleDoubleChoice::Keep && sequestered(path) {
            self.held_folders.insert(path.to_owned(), entry);
            return Ok(());
        }
        let identity = self.folder(path)?;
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
                self.item_arrived(&path, Item::Link);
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
                self.report
                    .warnings
                    .push(refusal.sentence(&path, Some(&text)));
                self.set_out(&path, Out::Symbolic(text));
                self.item_arrived(&path, Item::Link);
                self.skip(id, path, refusal.skip_reason());
                self.report.completed_entries.push(id);
            }
        }
        Ok(())
    }

    /// What the name a hard link links to holds now.
    fn link_target(&self, name: &str) -> Found {
        if self.others.contains_key(name) {
            return Found::Unresolved;
        }
        match self.node(name).map(|node| (node.path.explicit, &node.out)) {
            None => Found::Later,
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
                let path = output_path(&entry, self.limits)?;
                self.plan(&entry, &path)?;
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
                let path = output_path(&entry, self.limits)?;
                self.plan(&entry, &path)?;
                let (parent, _) = split_path(&path);
                self.folder(parent)?;
                self.set_out(&path, Out::Deferred(entry.id));
                self.item_arrived(&path, Item::Link);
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
                self.leave(&entry, SkipReason::LinkUnresolved);
                self.item_arrived(entry.name.display.trim_end_matches('/'), Item::NotExtracted);
                Ok(Flow::Continue)
            }
        }
    }

    /// A hard link to its own name keeps the file the earlier entry wrote
    /// there, which holds the data it links to, with the link's metadata.
    fn keep_as_link(&mut self, entry: &ArchiveEntry, path: &str) -> Result<Flow, ArchiveError> {
        let id = entry.id;
        let Some(node) = self.node_mut(path) else {
            return Err(ArchiveError::DestinationChanged);
        };
        let earlier = node.path.owner;
        node.path.owner = id;
        let Out::File {
            identity,
            hard_link,
            ..
        } = node.out
        else {
            return Err(ArchiveError::DestinationChanged);
        };
        self.report
            .completed_entries
            .retain(|&done| done != earlier);
        self.skip(earlier, path.to_owned(), SkipReason::Superseded);
        self.report.warnings.push(format!(
            "Wrote {path:?} as a copy of {path:?}, not as a hard link: this extraction did not write that file."
        ));
        if hard_link {
            self.report.links_created = self.report.links_created.saturating_sub(1);
            self.report.files_written += 1;
        }
        let mut restored = Restored::default();
        if let Some(metadata) = self
            .options
            .preserve_metadata
            .then(|| ExtractionEntryMetadata::from_entry(entry))
            .filter(|metadata| metadata.has_restorable_fields())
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
        self.set_out(
            path,
            Out::File {
                identity,
                restored,
                hard_link: false,
            },
        );
        self.report.completed_entries.push(id);
        Ok(Flow::Continue)
    }

    /// Create the hard link `path` to the file at `source`, which this
    /// extraction wrote, or a copy of it where the file system makes no
    /// link.
    fn link_now(
        &mut self,
        entry: &ArchiveEntry,
        path: &str,
        source: &str,
    ) -> Result<(), ArchiveError> {
        let Some(Out::File { identity, .. }) = self.node(source).map(|node| node.out.clone())
        else {
            return Err(ArchiveError::DestinationChanged);
        };
        let (source_parent, source_name) = split_path(source);
        let source_directory = open_path(self.root_dir, source_parent)?;
        identity
            .check_named(&source_directory, source_name)
            .map_err(|_| ArchiveError::DestinationChanged)?;
        let (parent, name) = split_path(path);
        self.folder(parent)?;
        let directory = open_path(self.root_dir, parent)?;
        match source_directory.hard_link(source_name, &directory, name) {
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
                    },
                );
                self.report.outputs.push(path.to_owned());
                self.report.links_created += 1;
                self.report.completed_entries.push(entry.id);
                self.item_arrived(path, Item::Link);
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                Err(conflict_error(1, vec![path.to_owned()]))
            }
            Err(error) => {
                self.report.warnings.push(format!(
                    "Wrote {path:?} as a copy of {source:?}: the file system did not create a hard link ({error})."
                ));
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
        let (parent, name) = split_path(path);
        if self.last_folder.as_deref() != Some(parent) {
            self.folder(parent)?;
            self.last_folder = Some(parent.to_owned());
        }
        let directory = open_path(self.root_dir, parent)?;
        let mut file = create_file_with_read(&directory, name, true).map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                conflict_error(1, vec![path.to_owned()])
            } else {
                ArchiveError::from(error)
            }
        })?;
        self.report.incomplete = Some(IncompleteExtractionEntry {
            entry_id: id,
            path: path.to_owned(),
            bytes_written: 0,
            replacing: false,
        });
        // Marked before any byte is written, as a file written from an
        // opened archive is.
        self.marker.file(&file, self.display_root, Some(path))?;
        match self.copy(&mut file, &directory, id, data) {
            Ok(()) => {}
            Err(Copy::Damaged) => {
                // The entry is not complete, so it is not an entry, as a
                // listing leaves it out. Only the file just made is removed.
                let identity = Identity::of(&file).map_err(ArchiveError::from)?;
                drop(file);
                identity
                    .check_named(&directory, name)
                    .map_err(|_| ArchiveError::DestinationChanged)?;
                directory.remove_file(name)?;
                self.report.incomplete = None;
                self.unplan(path, entry.size);
                return Ok(Flow::Stop);
            }
            Err(Copy::Failed(error)) => return Err(error),
        }
        // As for a file written from an opened archive: on a network volume
        // the file is flushed before it counts and before its times are set.
        if self.volume == Volume::Network {
            network_flush::flush(&file).map_err(|error| flush_failed(path, &error))?;
        }
        // Before the mode is restored, which may make the file read-only.
        if self.apple.waiting.contains_key(path) {
            self.item_arrived(path, Item::File(&file));
        }
        let mut restored = Restored::default();
        if let Some(metadata) = self
            .options
            .preserve_metadata
            .then(|| ExtractionEntryMetadata::from_entry(entry))
            .filter(|metadata| metadata.has_restorable_fields())
        {
            let applied = metadata.restore_file(&file, path);
            restored = applied.restored();
            applied.report(self.report);
        }
        let out = match Identity::of(&file) {
            Ok(identity) => Out::File {
                identity,
                restored,
                hard_link: false,
            },
            Err(error) => {
                self.report.warnings.push(format!(
                    "Could not identify {path:?} after writing it ({error}), so its hard links and the macOS metadata stored after it are not written."
                ));
                Out::Nothing
            }
        };
        self.set_out(path, out);
        self.report.files_written += 1;
        self.report.outputs.push(path.to_owned());
        self.report.completed_entries.push(id);
        self.report.incomplete = None;
        Ok(Flow::Continue)
    }

    /// Copy `data` into `file`, keeping the free-space reserve of the
    /// folder's volume.
    fn copy(
        &mut self,
        file: &mut File,
        directory: &Dir,
        id: EntryId,
        data: Data<'_>,
    ) -> Result<(), Copy> {
        let (started, limits, cancel) = (self.started, self.limits, self.cancel);
        let report = &mut *self.report;
        let progress = &mut *self.progress;
        let mut guard = SpaceGuard::new(file, directory);
        let mut sink = |chunk: &[u8]| -> Result<(), ArchiveError> {
            check_job(started, limits, cancel)?;
            guard.write_all(chunk)?;
            let count = chunk.len() as u64;
            report.bytes_written = report.bytes_written.saturating_add(count);
            if let Some(incomplete) = &mut report.incomplete {
                incomplete.bytes_written = incomplete.bytes_written.saturating_add(count);
            }
            progress(ExtractionProgress {
                phase: ExtractionPhase::Extracting,
                completed_entries: report.completed_entries.len() as u64,
                total_entries: 0,
                bytes_written: report.bytes_written,
                total_bytes: 0,
                current_entry: Some(id),
            });
            Ok(())
        };
        match data {
            Data::Stream(stream) => match stream.copy(&mut sink) {
                Ok(_) => Ok(()),
                Err(_) if stream.damage().is_some() => Err(Copy::Damaged),
                Err(error) => Err(Copy::Failed(error)),
            },
            Data::Bytes(bytes) => sink(&bytes).map_err(Copy::Failed),
            Data::Written(mut source) => {
                let mut buffer = vec![0_u8; 64 * 1024];
                loop {
                    let read = match io::Read::read(&mut source, &mut buffer) {
                        Ok(0) => return Ok(()),
                        Ok(read) => read,
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(error) => return Err(Copy::Failed(error.into())),
                    };
                    sink(&buffer[..read]).map_err(Copy::Failed)?;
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
                DeferredKind::Symbolic(target) => self.create_symlink(&entry, &path, &target)?,
                DeferredKind::HardLink(name) => match self.terminal(&name) {
                    // Planned when it arrived.
                    Terminal::File(source) => self.link_now(&entry, &path, &source)?,
                    Terminal::Symbolic(text) => {
                        let (parent, _) = split_path(&path);
                        let depth = parent.split('/').filter(|name| !name.is_empty()).count();
                        match Target::check(&text, depth, self.limits.max_path_bytes) {
                            Ok(target) => self.create_symlink(&entry, &path, &target)?,
                            Err(refusal) => {
                                self.report
                                    .warnings
                                    .push(refusal.sentence(&path, Some(&text)));
                                self.set_out(&path, Out::Symbolic(text));
                                self.skip(entry.id, path, refusal.skip_reason());
                                self.report.completed_entries.push(entry.id);
                            }
                        }
                    }
                    Terminal::Unresolved => {
                        self.set_out(&path, Out::Nothing);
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
        target: &Target,
    ) -> Result<(), ArchiveError> {
        let (parent, name) = split_path(path);
        // A target with no names is a folder that holds the link; else what
        // the target is in this extraction, as Windows needs to know.
        let folder = target.is_ancestor()
            || self
                .node(&target.resolve(parent))
                .is_some_and(|node| node.path.directory);
        let directory = open_path(self.root_dir, parent)?;
        match create_symlink(&directory, name, target, folder) {
            Ok(()) => {
                self.set_out(path, Out::Symbolic(target.render('/')));
                self.report.outputs.push(path.to_owned());
                self.report.links_created += 1;
                self.report.completed_entries.push(entry.id);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(conflict_error(1, vec![path.to_owned()]));
            }
            Err(error) => {
                let text = target.render('/');
                self.report.warnings.push(format!(
                    "Could not create the link {path:?} to {text:?}: {}. Nothing was written in its place.",
                    refusal_text(&error)
                ));
                self.set_out(path, Out::Nothing);
                self.skip(entry.id, path.to_owned(), SkipReason::LinkNotCreated);
                self.report.completed_entries.push(entry.id);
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
            folder
                .metadata
                .restore_directory(&directory, &path)
                .report(self.report);
        }
        Ok(())
    }

    /// Make the folder entries under `__MACOSX` that waited and hold no
    /// applied or left-out member; leave out the others, as a plan does.
    fn finish_held_folders(&mut self) -> Result<(), ArchiveError> {
        while let Some((path, entry)) = self.held_folders.pop_first() {
            self.check()?;
            let prefix = format!("{path}/");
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
                let identity = self.folder(&path)?;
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
        if ambiguous {
            // A member waiting for the item is no longer paired with it.
            if let Some(waiting) = self.take_waiting(&describes)
                && self.output(waiting.entry, Data::Bytes(waiting.bytes))? == Flow::Stop
            {
                return Ok(Flow::Stop);
            }
        }
        if !plain || entry.size > format::MAX_BYTES {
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
            Err(_) if stream.damage().is_some() => return Ok(Flow::Stop),
            Err(error) => return Err(error),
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
        validated_apple_double_path(&entry, self.limits)?;
        if keep {
            // `._.` is never written: left out when it describes a folder
            // of the archive, which is known at the end.
            self.apple.trailing.push((entry, describes));
            return Ok(Flow::Continue);
        }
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
        match item {
            Some(Out::File {
                identity,
                restored,
                hard_link: false,
            }) => {
                let result = self.reopen_and_apply(&describes, identity, restored, &bytes);
                self.consumed(&entry, &describes, result);
            }
            Some(Out::Folder {
                created: true,
                identity,
            }) => {
                let result = match open_path(self.root_dir, &describes) {
                    Ok(directory)
                        if identity.is_none_or(|identity| {
                            folder_identity(&directory).is_ok_and(|found| found == identity)
                        }) =>
                    {
                        self.set(&bytes, Item::Folder(&directory))
                    }
                    _ => {
                        self.report.warnings.push(format!(
                            "The macOS metadata in {:?} was not applied: {describes:?} changed after it was written.",
                            entry.name.display
                        ));
                        Err(AppleDoubleSkip::NotWritten)
                    }
                };
                self.consumed(&entry, &describes, result);
            }
            Some(Out::File { .. } | Out::Deferred(_) | Out::Symbolic(_)) => {
                let result = self.set(&bytes, Item::Link);
                self.consumed(&entry, &describes, result);
            }
            Some(Out::Nothing) => {
                let result = self.set(&bytes, Item::NotWritten);
                self.consumed(&entry, &describes, result);
            }
            // An explicit folder not made yet, an implicit one or nothing.
            Some(Out::Folder { created: false, .. }) | None => {
                let size = bytes.len() as u64;
                if self.apple.waiting_bytes.saturating_add(size) > MAX_WAITING_BYTES {
                    self.report.warnings.push(format!(
                        "Wrote {:?} as a file: more macOS metadata waited for its items than an extraction holds.",
                        entry.name.display
                    ));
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
        self.others.insert(entry.name.display.clone(), entry.id);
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

    /// The item at `path` arrived: the member waiting for it, if any, is
    /// applied to it or left out.
    fn item_arrived(&mut self, path: &str, item: Item<'_>) {
        let Some(waiting) = self.take_waiting(path) else {
            return;
        };
        let result = self.set(&waiting.bytes, item);
        self.consumed(&waiting.entry, path, result);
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
        self.set_out(
            path,
            Out::File {
                identity,
                restored: kept,
                hard_link: false,
            },
        );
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
                output_path(&entry, self.limits)?;
            }
        }
        // The members with metadata that Keep wrote, paired as a plan
        // pairs them.
        let kept = std::mem::take(&mut self.apple.kept);
        for (id, path, describes) in kept {
            let members = self.apple.describers.get(&describes).copied().unwrap_or(0);
            if !self.pairs(&describes, members) {
                continue;
            }
            let written = self.report.completed_entries.contains(&id);
            self.outcomes.insert(
                id,
                AppleDoubleOutcome {
                    entry_id: id,
                    path: path.clone(),
                    describes,
                    result: if written {
                        AppleDoubleResult::Kept { written: path }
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
