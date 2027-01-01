//! A window's archives one inside another (#54, see
//! `docs/decisions/nested-archives.md`): each level's folder history, the
//! entry each child was opened from, and the child that Forward opens
//! again after Back, Enclosing Folder or the path bar left it.
//!
//! A window keeps one [`Levels`] for the file it shows. The level a child
//! covers keeps what the window shows of it (`S`, the presentation's own
//! state), which this module never reads. The window opens a child with
//! its own job, through `open_nested`; this module says where each command
//! leads and what a level that is left leaves behind for Forward.

use std::ffi::OsStr;
use std::path::Path;
use std::sync::Arc;

use super::registry::save_archive_sealed;
use super::source::{Confidence, Detection, Interpretation, SourceLayer};
use super::support::{opens_name, plain_archive_extension, volume_extension};
use super::{
    ArchiveCapability, ArchiveEdits, ArchiveError, ArchiveLimits, ArchiveSnapshot,
    CancellationToken, EntryAccess, EntryId, EntryKind, ReviewRewrite, SavedArchive, StagedFiles,
    StagedInput, StreamLimits, WorkProgressSink, check_staged_files,
};

/// How many folders one level's history keeps, oldest dropped first.
pub const HISTORY_STEPS: usize = 128;

/// The folders one level has shown, in order, and the one it shows now.
/// `None` is the archive's root; a folder ends with `/`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FolderHistory {
    steps: Vec<Option<String>>,
    index: usize,
}

impl Default for FolderHistory {
    fn default() -> Self {
        Self {
            steps: vec![None],
            index: 0,
        }
    }
}

impl FolderHistory {
    /// The folder shown now.
    pub fn current(&self) -> Option<&str> {
        self.steps[self.index].as_deref()
    }

    pub fn steps(&self) -> &[Option<String>] {
        &self.steps
    }

    pub fn index(&self) -> usize {
        self.index
    }

    /// Show `folder` after the current step: the steps after it are no
    /// longer ahead, and only the last [`HISTORY_STEPS`] are kept.
    pub fn visit(&mut self, folder: Option<String>) {
        self.steps.truncate(self.index + 1);
        self.steps.push(folder);
        if self.steps.len() > HISTORY_STEPS {
            self.steps.remove(0);
        }
        self.index = self.steps.len() - 1;
    }

    /// The folder one step back or forward, without moving.
    pub fn peek(&self, back: bool) -> Option<&Option<String>> {
        let index = if back {
            self.index.checked_sub(1)?
        } else {
            self.index.checked_add(1)?
        };
        self.steps.get(index)
    }

    /// Move one step back or forward and return the folder shown there.
    pub fn step(&mut self, back: bool) -> Option<Option<String>> {
        let folder = self.peek(back)?.clone();
        if back {
            self.index -= 1;
        } else {
            self.index += 1;
        }
        Some(folder)
    }

    /// Return to an exact visit, even if the same folder occurs more than
    /// once. Keep both directions intact. A missing visit changes nothing.
    pub fn revisit(&mut self, index: usize) -> Option<Option<String>> {
        let folder = self.steps.get(index)?.clone();
        self.index = index;
        Some(folder)
    }

    /// Make the last step that shows `folder` the current one; false when
    /// no step shows it.
    pub fn seek(&mut self, folder: &Option<String>) -> bool {
        match self.steps.iter().rposition(|step| step == folder) {
            Some(index) => {
                self.index = index;
                true
            }
            None => false,
        }
    }

    /// [`Self::seek`], or a new last step for a folder no step shows.
    pub fn settle(&mut self, folder: &Option<String>) {
        if !self.seek(folder) {
            self.steps.push(folder.clone());
            if self.steps.len() > HISTORY_STEPS {
                self.steps.remove(0);
            }
            self.index = self.steps.len() - 1;
        }
    }

    /// Keep only the steps `keep` accepts; the root always stays. The
    /// current step is wherever [`Self::settle`] puts it next.
    pub fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.steps
            .retain(|step| step.as_deref().is_none_or(&mut keep));
        if self.steps.is_empty() {
            self.steps.push(None);
        }
        self.index = self.index.min(self.steps.len() - 1);
    }

    /// Hiding a branch returns to its visible parent. Coalesce adjacent
    /// visits to that parent on both sides of the current step.
    #[cfg(target_os = "macos")]
    pub fn hide_private_folders(&mut self) {
        for step in &mut self.steps {
            if let Some(folder) = step {
                folder.truncate(super::visible_archive_prefix(folder).len());
                if folder.is_empty() {
                    *step = None;
                }
            }
        }
        self.index = self.steps[..=self.index]
            .windows(2)
            .filter(|pair| pair[0] != pair[1])
            .count();
        self.steps.dedup();
    }

    /// Give every folder step its new path, as after a folder rename.
    pub fn rename(&mut self, mut rename: impl FnMut(&mut String)) {
        for path in self.steps.iter_mut().flatten() {
            rename(path);
        }
    }
}

/// Which of a parent's entries with one name an entry is, in the parent's
/// order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NameOrdinal {
    /// Its place among them, counted from 1.
    pub position: usize,
    /// How many entries have the name: 1 when no other entry has it.
    pub count: usize,
}

impl NameOrdinal {
    /// Where `entry` is among the entries of `snapshot` with the name
    /// `snapshot` shows for it. `None` when `snapshot` does not hold it.
    pub fn of(snapshot: &ArchiveSnapshot, entry: EntryId) -> Option<Self> {
        let name = &snapshot.entry(entry)?.name.display;
        let mut position = None;
        let mut count = 0;
        for candidate in snapshot
            .entries
            .iter()
            .filter(|candidate| candidate.name.display == *name)
        {
            count += 1;
            if candidate.id == entry {
                position = Some(count);
            }
        }
        Some(Self {
            position: position?,
            count,
        })
    }

    /// Whether other entries have the same name.
    pub fn shared(&self) -> bool {
        self.count > 1
    }
}

/// An entry of one level that the window opened as the next level. It
/// names the entry by its ID in the parent's metadata revision, as the
/// child's `LayerEntry` does; the name is for titles and the path bar.
/// The name, and its place among entries with the same name, tell whether
/// a parent read again with other metadata, as after Reopen, still holds
/// the same entry under that ID.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NestedEntry {
    pub entry_id: EntryId,
    /// The entry's path in its archive, as the window shows it.
    pub name: String,
    /// Which of the parent's entries with this name it is.
    pub ordinal: NameOrdinal,
    /// The interpretation the user chose for it with Open As, if any.
    pub open_as: Option<String>,
    /// The metadata revision of the parent it was opened from. One
    /// revision holds the same entries under the same IDs, however their
    /// names are read.
    pub parent_revision: String,
}

impl NestedEntry {
    /// Entry `entry_id` of `parent`, under the name `parent` shows now,
    /// to be opened as `open_as`. `None` when `parent` does not hold it.
    pub fn new(
        parent: &ArchiveSnapshot,
        entry_id: EntryId,
        open_as: Option<String>,
    ) -> Option<Self> {
        let record = parent.entry(entry_id)?;
        Some(Self {
            entry_id,
            name: record.name.display.clone(),
            ordinal: NameOrdinal::of(parent, entry_id)?,
            open_as,
            parent_revision: parent.metadata_revision.clone(),
        })
    }

    /// The entry's own name, without its folders.
    pub fn file_name(&self) -> &str {
        let name = self.name.trim_end_matches('/');
        name.rsplit_once('/').map_or(name, |(_, file)| file)
    }

    /// The folder of the parent that holds the entry, ending with `/`, or
    /// `None` for the root.
    pub fn folder(&self) -> Option<String> {
        self.name
            .trim_end_matches('/')
            .rsplit_once('/')
            .map(|(folder, _)| format!("{folder}/"))
    }

    /// This entry in `parent`, the level it was opened from, with the name
    /// `parent` shows now: the same ID in the same revision, whatever its
    /// name reads as after a reinterpretation of the filenames; in a
    /// parent read again with other metadata, the same ID only while it
    /// keeps its name and its place among the entries with that name.
    /// `None` when `parent` no longer holds it.
    pub fn found_in(&self, parent: &ArchiveSnapshot) -> Option<Self> {
        let found = Self::new(parent, self.entry_id, self.open_as.clone())?;
        (parent.metadata_revision == self.parent_revision || found.named_alike(self))
            .then_some(found)
    }

    /// Whether `other` names the same entry of the same parent: the same
    /// ID, in the same revision or under the same name in the same place
    /// among the entries with that name.
    pub fn same_entry(&self, other: &Self) -> bool {
        self.entry_id == other.entry_id
            && (self.parent_revision == other.parent_revision || self.named_alike(other))
    }

    /// Whether `other` opens the same entry in the same way. Another
    /// interpretation of it has folders of its own.
    pub fn opens_alike(&self, other: &Self) -> bool {
        self.open_as == other.open_as && self.same_entry(other)
    }

    /// The same name, as the same one of as many entries with it. A ZIP
    /// entry's ID is its record's index, so after a change before them
    /// another entry with the name can have the ID.
    fn named_alike(&self, other: &Self) -> bool {
        self.name == other.name && self.ordinal == other.ordinal
    }
}

/// A verified Save As associated with the child that was edited. Its
/// published file belongs to the caller, including if save-back fails.
#[derive(Debug)]
pub struct SavedNestedArchive {
    child: Arc<ArchiveSnapshot>,
    saved: SavedArchive,
    sha256: [u8; 32],
}

impl SavedNestedArchive {
    pub fn saved(&self) -> &SavedArchive {
        &self.saved
    }
}

fn copy_capabilities(snapshot: &ArchiveSnapshot) -> Option<super::ArchiveCapabilities> {
    let capabilities = snapshot.origin.as_ref()?.nested_copy_capabilities.clone()?;
    (!snapshot.inside_encrypted_layer()).then_some(capabilities)
}

impl ArchiveSnapshot {
    /// Let the desktop stage edits of a copied child. Its only publication
    /// target is a new file, and it keeps its original source identity.
    pub fn for_nested_editing(mut self) -> Self {
        if let Some(capabilities) = copy_capabilities(&self)
            && capabilities.supports(ArchiveCapability::SaveCopy)
        {
            self.capabilities = capabilities;
            if let Some(layer) = self
                .location
                .as_mut()
                .and_then(|location| location.layers.last_mut())
            {
                layer.read_only = None;
            }
        }
        self
    }
}

/// Save edits of a nested ZIP to a new, caller-owned file. The child
/// snapshot still refers to its original enclosing archive. Only the
/// resulting copy can later replace the enclosing entry.
pub fn save_nested_archive_copy(
    child: Arc<ArchiveSnapshot>,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    review: &ReviewRewrite<'_>,
    progress: &WorkProgressSink,
) -> Result<SavedNestedArchive, ArchiveError> {
    cancel.check()?;
    let capabilities = copy_capabilities(&child).ok_or_else(|| {
        ArchiveError::Unsupported("This nested archive cannot save an edited copy.".into())
    })?;
    let origin = child.origin.as_ref().ok_or(ArchiveError::SourceChanged)?;
    origin.source.check_private_copy()?;
    let writable = (child.capabilities() != &capabilities).then(|| {
        let mut writable = (*child).clone();
        writable.capabilities = capabilities;
        writable
    });
    let review = |metadata: &super::RewriteMetadataPreview| {
        let decision = review(metadata)?;
        origin.source.check_private_copy()?;
        Ok(decision)
    };
    let (saved, sha256) = save_archive_sealed(
        writable.as_ref().unwrap_or(&child),
        edits,
        destination,
        limits,
        cancel,
        &review,
        progress,
    )?;
    Ok(SavedNestedArchive {
        child,
        saved,
        sha256,
    })
}

/// Stage the verified saved child as a replacement of the precise entry
/// it was opened from. The provider still verifies and writes the parent
/// separately. This borrows the saved copy so a conflict leaves it available.
pub fn stage_nested_replacement(
    parent: &ArchiveSnapshot,
    child_save: &SavedNestedArchive,
    edits: ArchiveEdits<'_>,
    cancel: &CancellationToken,
) -> Result<StagedFiles, ArchiveError> {
    cancel.check()?;
    let writable_parent = copy_capabilities(parent)
        .filter(|capabilities| capabilities != parent.capabilities())
        .map(|capabilities| {
            let mut writable = parent.clone();
            writable.capabilities = capabilities;
            writable
        });
    let parent = writable_parent.as_ref().unwrap_or(parent);
    if parent.capabilities().provider != "zip-rs" {
        return Err(ArchiveError::Unsupported(
            "Saving a child back is available for enclosing ZIP archives.".into(),
        ));
    }
    parent.require(ArchiveCapability::SaveCopy)?;
    parent.require(ArchiveCapability::AddFiles)?;
    let child = &child_save.child;
    let source = child.origin.as_ref().and_then(|origin| {
        origin
            .source
            .identity()
            .layers
            .iter()
            .rev()
            .find_map(|layer| match layer {
                SourceLayer::Entry {
                    snapshot,
                    metadata_revision,
                    entry_id,
                    provider,
                    ..
                } => Some((snapshot, metadata_revision, *entry_id, provider)),
                _ => None,
            })
    });
    let Some((snapshot, revision, entry, provider)) = source else {
        return Err(ArchiveError::Unsupported(
            "The child was not opened from an entry of this archive.".into(),
        ));
    };
    if *snapshot != parent.id
        || *revision != parent.metadata_revision
        || *provider != parent.capabilities().provider
    {
        return Err(ArchiveError::SourceChanged);
    }
    let record = parent.entry(entry).ok_or(ArchiveError::SourceChanged)?;
    if edits.removed.contains(&entry)
        || edits.renamed.contains_key(&entry)
        || edits.files.replaced.contains_key(&entry)
        || edits.files.cleanup_proofs.contains_key(&entry)
    {
        return Err(ArchiveError::Unsupported(
            "The enclosing entry already has a staged rename, removal, or content change. Keep the saved child separately or resolve that edit first.".into(),
        ));
    }
    if record.encrypted || child.inside_encrypted_layer() {
        return Err(ArchiveError::Unsupported(
            "Saving a child back through a protected archive layer is unavailable. Keep the saved child separately.".into(),
        ));
    }
    child.check_backing()?;
    let saved = &child_save.saved.snapshot;
    let replacement =
        StagedInput::from_saved_child(saved.path().to_owned(), parent, entry, child_save.sha256)?;
    saved
        .session
        .verify_metadata(&ArchiveLimits::user_started(), cancel)?;
    replacement.verify_explicit_rewrite()?;
    let mut files = edits.files.clone();
    files.replaced.insert(entry, replacement);
    check_staged_files(
        parent,
        ArchiveEdits {
            files: &files,
            ..edits
        },
        cancel,
    )?;
    Ok(files)
}

/// A level the window shows behind its child.
#[derive(Debug)]
pub struct Outer<S> {
    /// The level's folder history, as it was when the child opened.
    pub history: FolderHistory,
    /// What the window keeps of the level while the child covers it.
    pub kept: S,
    /// The entry the child was opened from.
    pub child: NestedEntry,
}

/// A child that was left, which Forward opens again: its entry, its folder
/// history as it was left, and its own child that was left before it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Revisit {
    pub entry: NestedEntry,
    pub history: FolderHistory,
    pub then: Option<Box<Revisit>>,
}

/// Where Back or Forward leads from the current level.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Step {
    /// Another folder of the current level's history.
    Folder,
    /// The level behind the current one, at its folder with the entry the
    /// child came from.
    Leave,
    /// This entry of the current level, opened again.
    Enter(NestedEntry),
}

/// The levels behind the one a window shows, outermost first, and the
/// child the current level left last.
#[derive(Debug)]
pub struct Levels<S> {
    outer: Vec<Outer<S>>,
    forward: Option<Revisit>,
}

impl<S> Default for Levels<S> {
    fn default() -> Self {
        Self {
            outer: Vec::new(),
            forward: None,
        }
    }
}

impl<S> Levels<S> {
    /// How many levels are behind the current one: 0 while the window
    /// shows the file itself.
    pub fn depth(&self) -> usize {
        self.outer.len()
    }

    pub fn is_nested(&self) -> bool {
        !self.outer.is_empty()
    }

    /// The levels behind the current one, outermost first.
    pub fn outer(&self) -> &[Outer<S>] {
        &self.outer
    }

    pub fn outer_mut(&mut self) -> &mut [Outer<S>] {
        &mut self.outer
    }

    /// The entry the current level was opened from.
    pub fn current_entry(&self) -> Option<&NestedEntry> {
        self.outer.last().map(|outer| &outer.child)
    }

    /// The child the current level left, which Forward opens again.
    pub fn ahead(&self) -> Option<&Revisit> {
        self.forward.as_ref()
    }

    /// Where Back leads from the current level, whose history is `history`.
    pub fn back(&self, history: &FolderHistory) -> Option<Step> {
        if history.peek(true).is_some() {
            Some(Step::Folder)
        } else if self.is_nested() {
            Some(Step::Leave)
        } else {
            None
        }
    }

    /// Where Forward leads from the current level, whose history is
    /// `history`.
    pub fn forward(&self, history: &FolderHistory) -> Option<Step> {
        if history.peek(false).is_some() {
            Some(Step::Folder)
        } else {
            self.forward
                .as_ref()
                .map(|revisit| Step::Enter(revisit.entry.clone()))
        }
    }

    /// The current level showed a folder it had not shown at this step:
    /// the child it left is no longer ahead.
    pub fn visited(&mut self) {
        self.forward = None;
    }

    /// A child of the current level opened from `entry`. The current level,
    /// with its `history` and what the window `kept` of it, goes behind the
    /// child. Returns the child's history: as it was left, when this is the
    /// child Forward opens again, read the same way, and otherwise its root.
    pub fn enter(&mut self, history: FolderHistory, kept: S, entry: NestedEntry) -> FolderHistory {
        let revisit = self
            .forward
            .take()
            .filter(|revisit| revisit.entry.opens_alike(&entry));
        self.outer.push(Outer {
            history,
            kept,
            child: entry,
        });
        match revisit {
            Some(revisit) => {
                self.forward = revisit.then.map(|then| *then);
                revisit.history
            }
            None => FolderHistory::default(),
        }
    }

    /// Leave the current level, whose history is `history`, for the one
    /// behind it, which is returned. The level left becomes the child that
    /// Forward opens again; the window releases what it held of it.
    pub fn leave(&mut self, history: FolderHistory) -> Option<Outer<S>> {
        let outer = self.outer.pop()?;
        self.forward = Some(Revisit {
            entry: outer.child.clone(),
            history,
            then: self.forward.take().map(Box::new),
        });
        Some(outer)
    }

    /// Drop every level behind the current one and what Forward would
    /// open, as when another file opens or the window closes. Returns the
    /// levels, outermost first, for the window to release.
    pub fn clear(&mut self) -> Vec<Outer<S>> {
        self.forward = None;
        std::mem::take(&mut self.outer)
    }
}

/// Whether and how the window offers to open an entry as an archive.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NestedOffer {
    /// The entry's name belongs to a format this build opens: the row
    /// menu's Open Archive opens it in the window, and so do a double-click
    /// and Go > Open for a plain archive ([`plain_archive_name`]). Its
    /// content still decides how it is read.
    ByName,
    /// A file whose name belongs to no format this build opens: Open as
    /// Archive tries its content. A double-click hands it to the default
    /// app, after a question when the content is an archive ([`FileContents`]).
    ByContent,
    /// The entry cannot be opened as an archive, for this reason.
    Unavailable(String),
}

impl NestedOffer {
    /// Whether the entry can be tried as an archive at all.
    pub fn available(&self) -> bool {
        !matches!(self, Self::Unavailable(_))
    }
}

/// How the window offers to open `entry` of `snapshot` as an archive. It
/// reads nothing: the name offers the command and the open decides by
/// content. A folder, an empty file and an entry the archive cannot stream
/// are not offered, with the reason; an entry that needs the archive's
/// password is.
pub fn nested_offer(snapshot: &ArchiveSnapshot, entry: EntryId) -> NestedOffer {
    let Some(record) = snapshot.entry(entry) else {
        return NestedOffer::Unavailable("The item is no longer in this archive.".into());
    };
    let name = record.name.display.trim_end_matches('/');
    let file_name = name.rsplit_once('/').map_or(name, |(_, file)| file);
    if record.kind != EntryKind::File || record.is_directory {
        return NestedOffer::Unavailable(format!(
            "“{file_name}” is not a file, so it cannot be opened as an archive."
        ));
    }
    if record.container.size == Some(0) {
        return NestedOffer::Unavailable(format!(
            "“{file_name}” is empty, so it holds no archive."
        ));
    }
    match snapshot.check_entry(EntryAccess::Extract, entry) {
        // An entry encrypted in its archive is offered: the window asks
        // for the password before the copy.
        Ok(()) | Err(ArchiveError::PasswordRequired { .. }) => {}
        Err(error) => return NestedOffer::Unavailable(error.to_string()),
    }
    if named_as_archive(file_name) {
        NestedOffer::ByName
    } else {
        NestedOffer::ByContent
    }
}

/// Whether `name`, a file's path in an archive, ends with the extension of
/// a format this build opens. The window then offers Open Archive for it,
/// turned off with the reason when [`nested_offer`] finds it unavailable.
/// A folder's path, which ends with `/`, names no archive.
pub fn named_as_archive(name: &str) -> bool {
    !name.ends_with('/')
        && Path::new(name).file_name().is_some_and(|name| {
            opens_name(name)
                || Path::new(name)
                    .extension()
                    .and_then(OsStr::to_str)
                    .is_some_and(volume_extension)
        })
}

/// Whether `name`, a file's path in an archive, is the name of an archive
/// and of nothing else ([`plain_archive_extension`]), and this build opens it.
/// Otherwise the contents decide, and the user is asked (#1057).
pub fn plain_archive_name(name: &str) -> bool {
    named_as_archive(name)
        && Path::new(name)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(plain_archive_extension)
}

/// Whether `entry` is a disk, a partition, a volume, a snapshot or a track
/// that an image or a partition table describes, rather than a file that
/// somebody put into the archive (#1057). It opens where it is, so it needs
/// no copy.
pub fn is_disk_part(snapshot: &ArchiveSnapshot, entry: EntryId) -> bool {
    snapshot.session.is_disk_part(entry)
}

/// What the bytes of a file are, for the choice between the program its name
/// belongs to and a window of ArcForge (#1057).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum FileContents {
    /// Nothing that opens as an archive without a choice: any other file,
    /// or one with an archive somewhere inside, such as a picture with a
    /// ZIP after it.
    Other,
    /// A file whose parts this build lists and that nobody calls an archive:
    /// a program or library, an OLE compound file such as an old Word
    /// document, macOS metadata, or one compressed file.
    Parts,
    /// An archive.
    Archive,
}

impl FileContents {
    /// What `detection` found, from the reading that opens by default, or
    /// from all readings of the whole file when the user would have to
    /// choose one.
    pub fn of(detection: &Detection) -> Self {
        let kind = |found: &Interpretation| {
            // Detection does not tell an installer database from another
            // compound file, and then names the provider.
            if found.provider == super::stream::STREAM_PROVIDER
                || found.provider == "compound-rs"
                || matches!(
                    found.format.as_str(),
                    "pe" | "object-files" | "appledouble" | "applesingle"
                )
            {
                Self::Parts
            } else {
                Self::Archive
            }
        };
        match detection.default {
            Some(index) => detection.interpretations.get(index).map(kind),
            None => detection
                .interpretations
                .iter()
                .filter(|found| {
                    found.confidence != Confidence::Explicit && found.is_whole(detection.length)
                })
                .map(kind)
                .max(),
        }
        .unwrap_or(Self::Other)
    }
}
