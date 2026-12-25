use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::sync::Arc;

use super::extraction::{portable_collision_key, validate_archive_path, validate_portable_path};
use super::{
    ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveSnapshot, CancellationToken, EntryId,
    EntryKind, EntryLink, ExtractionLimits, FilenameEncoding, NameProvenance, NameResolution,
    NameState, StagedFiles, StagedInput, StoredNames, Utf8Conversions,
};

pub type Renames = BTreeMap<EntryId, Arc<str>>;

/// Folders staged by New Folder, as interpreted paths ending in `/`. The
/// next save writes each one as an explicit directory record.
pub type NewFolders = BTreeSet<Arc<str>>;

/// An empty set for tests that build edits without new folders.
#[cfg(test)]
pub(crate) static NO_NEW_FOLDERS: NewFolders = NewFolders::new();

/// The longest comment a classic ZIP end record can hold.
pub const MAX_ZIP_COMMENT_BYTES: usize = u16::MAX as usize;

/// The longest archive comment official RAR writes, for RAR 5 and for RAR
/// 2.9 to 4, whose comment records have sizes of 32 bits or more. RAR 7.23's
/// rar.txt says of the `c` command: "Comment length is limited to 256 KB."
/// UnRAR 7.23 defines the same number, `MAXCMTSIZE 0x40000`, in rardefs.hpp.
pub const MAX_RAR_COMMENT_BYTES: usize = 0x40000;

/// The longest comment a RAR 1.5 or 2.0 archive holds. Its comment block
/// records its size in a 16-bit header size that also covers the block's 13
/// bytes of fields, and rars writes the text there as it is.
pub const MAX_RAR15_COMMENT_BYTES: usize = u16::MAX as usize - 13;

/// The longest archive comment any format ArcForge edits takes. Each archive
/// has its own limit; see [`ArchiveSnapshot::archive_comment_limit`].
pub const MAX_ARCHIVE_COMMENT_BYTES: usize = MAX_RAR_COMMENT_BYTES;

#[derive(Clone, Copy)]
pub struct ArchiveEdits<'a> {
    pub removed: &'a BTreeSet<EntryId>,
    pub renamed: &'a Renames,
    /// Explicit representation changes; independent from display-only choices.
    pub utf8: &'a Utf8Conversions,
    /// A replacement archive comment, written as UTF-8 in the end record.
    /// `None` keeps the original bytes; an empty string removes the comment.
    pub archive_comment: Option<&'a str>,
    pub new_folders: &'a NewFolders,
    /// Files and folders from disk to add, file entries they replace, and
    /// copies of entries.
    pub files: &'a StagedFiles,
}

impl ArchiveEdits<'_> {
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty()
            && self.renamed.is_empty()
            && self.utf8.is_empty()
            && self.archive_comment.is_none()
            && self.new_folders.is_empty()
            && self.files.is_empty()
    }

    /// `folder` (without a trailing slash) holds an entry, is a directory
    /// record, or is or contains a staged new folder.
    fn folder_exists(&self, snapshot: &ArchiveSnapshot, folder: &str) -> bool {
        let prefix = format!("{folder}/");
        snapshot.entries.iter().any(|entry| {
            !self.removed.contains(&entry.id) && effective_name(entry, self).starts_with(&prefix)
        }) || self
            .new_folders
            .iter()
            .chain(self.files.added.keys())
            .chain(self.files.copied.keys())
            .any(|path| path.starts_with(&prefix))
    }
}

/// Plan an empty folder `name` inside `parent`, an interpreted folder path
/// (empty for the archive root). Returns the new folder's path ending in `/`.
/// The name must be portable and must not match an existing file or folder
/// under portable case and Unicode rules.
pub fn plan_new_folder(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    parent: &str,
    name: &str,
    cancel: &CancellationToken,
) -> Result<Arc<str>, ArchiveError> {
    super::capabilities::require_editing()?;
    cancel.check()?;
    snapshot.require(ArchiveCapability::NewFolder)?;
    let parent = parent.strip_suffix('/').unwrap_or(parent);
    if parent.starts_with('/') || parent.contains("//") {
        return Err(ArchiveError::Unsupported(
            "enter the parent as a folder path inside the archive".into(),
        ));
    }
    if name.is_empty() || name.contains('/') {
        return Err(ArchiveError::Unsupported(
            "enter a folder name without a folder separator".into(),
        ));
    }
    snapshot.session.check_new_entries(parent)?;
    let path = if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    };
    if let Some(reason) = StoredNames::of_archive(&snapshot.capabilities().format.id).problem(&path)
    {
        return Err(ArchiveError::Unsupported(format!(
            "this folder name cannot be used: {reason}"
        )));
    }
    // The name is typed and must fit every system. The folder is there.
    let limits = ExtractionLimits::default();
    validate_portable_path(0, name, &limits)
        .and_then(|()| validate_archive_path(0, &path, &limits))
        .map_err(|error| match error {
            ArchiveError::UnsafeEntryPath { reason, .. } => {
                ArchiveError::Unsupported(format!("this folder name cannot be used: {reason}"))
            }
            other => other,
        })?;
    if !parent.is_empty() && !edits.folder_exists(snapshot, parent) {
        return Err(ArchiveError::Unsupported(format!(
            "the folder {parent} does not exist"
        )));
    }
    if edits.folder_exists(snapshot, &path) {
        return Err(ArchiveError::Unsupported(format!(
            "a folder named {path} already exists in the archive"
        )));
    }
    let mut new_folders = edits.new_folders.clone();
    let folder: Arc<str> = Arc::from(format!("{path}/"));
    new_folders.insert(folder.clone());
    check_new_folders(
        snapshot,
        ArchiveEdits {
            new_folders: &new_folders,
            ..edits
        },
        cancel,
    )?;
    Ok(folder)
}

/// The entry's path after the staged renames and conversions.
pub(super) fn effective_name<'a>(entry: &'a ArchiveEntry, edits: &ArchiveEdits<'a>) -> &'a str {
    edits
        .renamed
        .get(&entry.id)
        .map(|name| &**name)
        .or_else(|| {
            edits
                .utf8
                .get(&entry.id)
                .map(|conversion| conversion.name())
        })
        .unwrap_or(&entry.name.display)
}

/// Refuse a plan whose moved or renamed folders would merge with a folder
/// outside it: no entry, staged new folder or staged file outside the plan
/// may lie in a reserved folder. A staged file is outside the plan when it
/// keeps its path from `before`.
fn check_reserved_outside(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    before: &StagedFiles,
    reserved: &[&str],
    planned: &Renames,
    planned_folders: &NewFolders,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    if reserved.is_empty() {
        return Ok(());
    }
    let keys = reserved
        .iter()
        .map(|folder| portable_collision_key(folder))
        .collect::<BTreeSet<_>>();
    let occupied = |path: &str| {
        prefixes(path.strip_suffix('/').unwrap_or(path))
            .map(|(prefix, _)| prefix)
            .find(|prefix| keys.contains(&portable_collision_key(prefix)))
            .map(|prefix| {
                ArchiveError::Unsupported(format!(
                    "a folder named {prefix} already exists in the archive"
                ))
            })
    };
    for folder in edits.new_folders.difference(planned_folders) {
        cancel.check()?;
        if let Some(error) = occupied(folder) {
            return Err(error);
        }
    }
    let unmoved = edits
        .files
        .added
        .keys()
        .filter(|path| before.added.contains_key(*path))
        .chain(
            edits
                .files
                .copied
                .keys()
                .filter(|path| before.copied.contains_key(*path)),
        );
    for path in unmoved {
        cancel.check()?;
        if let Some(error) = occupied(path) {
            return Err(error);
        }
    }
    for entry in &snapshot.entries {
        cancel.check()?;
        if edits.removed.contains(&entry.id) || planned.contains_key(&entry.id) {
            continue;
        }
        if let Some(error) = occupied(effective_name(entry, &edits)) {
            return Err(error);
        }
    }
    Ok(())
}

/// Check staged new folders against each other and against the effective
/// entry paths: a new folder must not share a path with a file or another
/// folder record, and must not differ only in case or Unicode form from a
/// folder that already exists.
pub fn check_new_folders(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    super::capabilities::require_editing()?;
    let exists = |path: &str| {
        ArchiveError::Unsupported(format!(
            "an item named {path} already exists in the archive"
        ))
    };
    let limits = ExtractionLimits::default();
    // Every new folder and its parents, by portable key.
    let mut nodes = BTreeMap::<String, FolderNode<'_>>::new();
    for folder in edits.new_folders {
        cancel.check()?;
        // A move or rename builds the path anew, so check it every time.
        let path = folder
            .strip_suffix('/')
            .filter(|path| !path.is_empty())
            .ok_or_else(|| ArchiveError::Unsupported(format!("{folder} is not a folder path")))?;
        validate_archive_path(0, path, &limits).map_err(|error| match error {
            ArchiveError::UnsafeEntryPath { reason, .. } => ArchiveError::Unsupported(format!(
                "the folder path {path} cannot be used: {reason}"
            )),
            other => other,
        })?;
        for (prefix, leaf) in prefixes(path) {
            match nodes.entry(portable_collision_key(prefix)) {
                Entry::Occupied(mut found) => {
                    let node = found.get_mut();
                    if node.spelling != prefix || (node.explicit && leaf) {
                        return Err(exists(prefix));
                    }
                    node.explicit |= leaf;
                }
                Entry::Vacant(slot) => {
                    slot.insert(FolderNode {
                        spelling: prefix,
                        explicit: leaf,
                        same_spelling: false,
                        other_spelling: false,
                    });
                }
            }
        }
    }
    if nodes.is_empty() {
        return Ok(());
    }
    for entry in &snapshot.entries {
        cancel.check()?;
        if edits.removed.contains(&entry.id) {
            continue;
        }
        let name = effective_name(entry, &edits);
        let path = name.strip_suffix('/').unwrap_or(name);
        for (prefix, leaf) in prefixes(path) {
            let Some(node) = nodes.get_mut(&portable_collision_key(prefix)) else {
                break;
            };
            // A file where a folder goes, or a second record for a new folder.
            if (leaf && !entry.is_directory) || (leaf && node.explicit) {
                return Err(exists(prefix));
            }
            if node.spelling == prefix {
                node.same_spelling = true;
            } else {
                node.other_spelling = true;
            }
        }
    }
    // A folder spelled only another way would become a second folder that
    // differs in case or Unicode form. An archive that already has both
    // spellings keeps them.
    match nodes
        .values()
        .find(|node| node.other_spelling && !node.same_spelling)
    {
        Some(node) => Err(exists(node.spelling)),
        None => Ok(()),
    }
}

/// Check files and folders staged from disk against the document before a
/// save writes them. A replaced entry must be a file that stays; an added
/// path must be portable, must not exist yet in any spelling, and every
/// folder above it must be a folder spelled as the archive spells it.
pub fn check_staged_files(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    super::capabilities::require_editing()?;
    let files = edits.files;
    if files.is_empty() {
        return Ok(());
    }
    if !files.added.is_empty() || !files.replaced.is_empty() {
        snapshot.require(ArchiveCapability::AddFiles)?;
    }
    if !files.copied.is_empty() {
        snapshot.require(ArchiveCapability::CopyEntries)?;
    }
    if files.password.is_some() {
        snapshot.require(ArchiveCapability::ChangePassword)?;
    }
    for (path, &id) in &files.copied {
        let entry = usize::try_from(id)
            .ok()
            .and_then(|index| snapshot.entries.get(index))
            .filter(|entry| entry.id == id)
            .ok_or(ArchiveError::EntryNotFound(id))?;
        require_copyable(snapshot, entry)?;
        if path.ends_with('/') != entry.is_directory {
            return Err(ArchiveError::Unsupported(format!(
                "{path} is not a {} path",
                if entry.is_directory { "folder" } else { "file" }
            )));
        }
    }
    if files.added.values().any(StagedInput::is_saved_child) {
        return Err(ArchiveError::SourceChanged);
    }
    for (&id, input) in &files.replaced {
        input.check_replacement_target(snapshot, id)?;
        let entry = usize::try_from(id)
            .ok()
            .and_then(|index| snapshot.entries.get(index))
            .filter(|entry| entry.id == id)
            .ok_or(ArchiveError::EntryNotFound(id))?;
        if edits.removed.contains(&id)
            || input.directory
            || entry.is_directory
            || entry.encrypted && !rewrites_encrypted(snapshot)
            || entry.kind != EntryKind::File
        {
            return Err(ArchiveError::Unsupported(format!(
                "{} cannot be replaced by a file",
                effective_name(entry, &edits)
            )));
        }
    }
    let exists = |path: &str| {
        ArchiveError::Unsupported(format!(
            "an item named {path} already exists in the archive"
        ))
    };
    // Every path the document has without the added items, by portable key:
    // its spellings, and whether it is a folder.
    let mut taken = Taken::new();
    // Folders with a record of their own, retained or new; a staged folder
    // record may go only where a folder is implied by its contents.
    let mut explicit = BTreeSet::new();
    for entry in &snapshot.entries {
        cancel.check()?;
        if edits.removed.contains(&entry.id) {
            continue;
        }
        let name = effective_name(entry, &edits);
        let path = name.strip_suffix('/').unwrap_or(name);
        for (prefix, leaf) in prefixes(path) {
            note(&mut taken, prefix, !leaf || entry.is_directory);
        }
        if entry.is_directory {
            explicit.insert(portable_collision_key(path));
        }
    }
    for folder in edits.new_folders {
        let path = folder.strip_suffix('/').unwrap_or(folder);
        for (prefix, _) in prefixes(path) {
            note(&mut taken, prefix, true);
        }
        explicit.insert(portable_collision_key(path));
    }
    let limits = ExtractionLimits::default();
    let mut added = BTreeMap::<String, (&str, bool)>::new();
    let staged = files
        .added
        .iter()
        .map(|(path, input)| (path, input.directory))
        .chain(files.copied.keys().map(|path| (path, path.ends_with('/'))));
    let names = StoredNames::of_archive(&snapshot.capabilities().format.id);
    for (path, directory) in staged {
        cancel.check()?;
        let trimmed = match (directory, path.strip_suffix('/')) {
            (true, Some(folder)) if !folder.is_empty() => folder,
            (false, None) if !path.is_empty() => &**path,
            _ => {
                return Err(ArchiveError::Unsupported(format!(
                    "{path} is not a {} path",
                    if directory { "folder" } else { "file" }
                )));
            }
        };
        validate_archive_path(0, trimmed, &limits).map_err(|error| match error {
            ArchiveError::UnsafeEntryPath { reason, .. } => {
                ArchiveError::Unsupported(format!("the path {trimmed} cannot be used: {reason}"))
            }
            other => other,
        })?;
        if let Some(reason) = names.problem(trimmed) {
            return Err(ArchiveError::Unsupported(format!(
                "the path {trimmed} cannot be used: {reason}"
            )));
        }
        let key = portable_collision_key(trimmed);
        let implied = directory
            && !explicit.contains(&key)
            && taken
                .get(&key)
                .is_some_and(|(spellings, folder)| *folder && spellings.contains(trimmed));
        if (taken.contains_key(&key) && !implied)
            || added.insert(key, (trimmed, directory)).is_some()
        {
            return Err(exists(trimmed));
        }
    }
    for &(path, _) in added.values() {
        cancel.check()?;
        for (prefix, leaf) in prefixes(path) {
            if leaf {
                break;
            }
            let key = portable_collision_key(prefix);
            let fits = match (taken.get(&key), added.get(&key)) {
                (Some((spellings, folder)), _) => *folder && spellings.contains(prefix),
                (None, Some(&(spelling, folder))) => folder && spelling == prefix,
                (None, None) => true,
            };
            if !fits {
                return Err(exists(prefix));
            }
        }
    }
    Ok(())
}

/// Paths by portable key: their spellings, and whether any is a folder.
type Taken<'a> = BTreeMap<String, (BTreeSet<&'a str>, bool)>;

fn note<'a>(taken: &mut Taken<'a>, path: &'a str, folder: bool) {
    let (spellings, is_folder) = taken.entry(portable_collision_key(path)).or_default();
    *is_folder |= folder;
    spellings.insert(path);
}

struct FolderNode<'a> {
    spelling: &'a str,
    /// A new folder ends here, not only passes through.
    explicit: bool,
    /// Some entry outside the new folders has this exact spelling.
    same_spelling: bool,
    /// Some entry outside the new folders spells this path another way.
    other_spelling: bool,
}

/// Check a replacement archive comment before it is staged.
pub fn validate_archive_comment(
    snapshot: &ArchiveSnapshot,
    comment: &str,
) -> Result<(), ArchiveError> {
    snapshot.require(ArchiveCapability::EditComment)?;
    snapshot.session.check_archive_comment(comment)
}

/// The ZIP rules for an archive comment, shared with the writer.
pub(crate) fn check_archive_comment(comment: &str) -> Result<(), ArchiveError> {
    if comment.len() > MAX_ZIP_COMMENT_BYTES {
        return Err(ArchiveError::LimitExceeded(format!(
            "archive comment longer than {MAX_ZIP_COMMENT_BYTES} bytes of UTF-8, the most a ZIP end record holds"
        )));
    }
    // Readers find the end record by scanning back for its signature, so a
    // comment that contains one could be mistaken for the end of the archive.
    // The length field just before the comment can complete one too.
    let mut framed = (comment.len() as u16).to_le_bytes().to_vec();
    framed.extend_from_slice(comment.as_bytes());
    if contains_end_signature(&framed) {
        return Err(ArchiveError::Unsupported(
            "the comment contains a ZIP end-record signature".into(),
        ));
    }
    Ok(())
}

/// True if `bytes` contains an end-record or ZIP64 end-record signature.
pub(crate) fn contains_end_signature(bytes: &[u8]) -> bool {
    [b"PK\x05\x06", b"PK\x06\x06", b"PK\x06\x07"]
        .iter()
        .any(|signature| bytes.windows(4).any(|window| window == *signature))
}

/// New paths from a rename or move plan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PathPlan {
    /// New names for the entries the plan changes, to merge into the staged
    /// renames.
    pub renamed: Renames,
    /// Every staged new folder after the plan; a new folder inside a moved or
    /// renamed folder follows it.
    pub new_folders: NewFolders,
    /// Every staged file and copy after the plan; one inside a moved or
    /// renamed folder follows it.
    pub files: StagedFiles,
}

#[derive(Clone, Copy)]
pub enum RenameTarget<'a> {
    Entry(EntryId),
    /// An interpreted folder path, optionally ending in one slash.
    Folder(&'a str),
    /// A staged new file, added from disk or copied, by its path.
    Staged(&'a str),
}

/// The staged new file `path`, which must not be a folder.
fn staged_file<'a>(edits: &ArchiveEdits<'a>, path: &str) -> Result<&'a str, ArchiveError> {
    edits
        .files
        .added
        .get_key_value(path)
        .filter(|(_, input)| !input.directory)
        .map(|(path, _)| &**path)
        .or_else(|| {
            edits
                .files
                .copied
                .get_key_value(path)
                .filter(|(path, _)| !path.ends_with('/'))
                .map(|(path, _)| &**path)
        })
        .ok_or_else(|| ArchiveError::Unsupported(format!("{path} is no longer staged")))
}

/// Move the staged new file `from` to `to`, which no staged item may hold.
fn move_staged(files: &mut StagedFiles, from: &str, to: &str) -> Result<(), ArchiveError> {
    if from != to && files.contains_path(to) {
        return Err(ArchiveError::Unsupported(format!(
            "an item named {to} already exists in the archive"
        )));
    }
    if let Some(input) = files.added.remove(from) {
        files.added.insert(Arc::from(to), input);
    } else if let Some(id) = files.copied.remove(from) {
        files.copied.insert(Arc::from(to), id);
    }
    Ok(())
}

/// Plan a basename change against the effective document. A folder move
/// includes its directory records and every child, regardless of the view.
pub fn plan_rename(
    snapshot: &ArchiveSnapshot,
    removed: &BTreeSet<EntryId>,
    target: RenameTarget<'_>,
    basename: &str,
    cancel: &CancellationToken,
) -> Result<Renames, ArchiveError> {
    plan_rename_with_edits(
        snapshot,
        ArchiveEdits {
            removed,
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &NewFolders::new(),
            files: &super::NO_STAGED_FILES,
        },
        target,
        basename,
        cancel,
    )
    .map(|plan| plan.renamed)
}

/// Plan against the effective snapshot while retaining earlier representation
/// changes. A rename above a conversion uses that conversion's comment policy.
pub fn plan_rename_with_edits(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    target: RenameTarget<'_>,
    basename: &str,
    cancel: &CancellationToken,
) -> Result<PathPlan, ArchiveError> {
    super::capabilities::require_editing()?;
    cancel.check()?;
    snapshot.require(ArchiveCapability::Rename)?;
    let removed = edits.removed;
    let (old_path, directory, id) = match target {
        RenameTarget::Entry(id) => {
            let entry = entry_by_id(snapshot, id)?;
            if removed.contains(&id) {
                return Err(ArchiveError::EntryNotFound(id));
            }
            require_renamable(snapshot, entry)?;
            (&*entry.name.display, entry.is_directory, Some(id))
        }
        RenameTarget::Folder(path) => (path, true, None),
        RenameTarget::Staged(path) => (staged_file(&edits, path)?, false, None),
    };
    let staged_target = matches!(target, RenameTarget::Staged(_));
    let old_path = if directory {
        old_path.strip_suffix('/').unwrap_or(old_path)
    } else {
        old_path
    };
    if old_path.is_empty() {
        return Err(ArchiveError::Unsupported(
            "select an archive entry or a named folder".into(),
        ));
    }
    if basename.contains('/') {
        return Err(ArchiveError::Unsupported(
            "enter a name without a folder separator".into(),
        ));
    }
    validate_portable_path(
        id.unwrap_or_default(),
        basename,
        &ExtractionLimits::default(),
    )?;
    let destination = old_path.rsplit_once('/').map_or_else(
        || basename.to_owned(),
        |(parent, _)| format!("{parent}/{basename}"),
    );
    let old_prefix = format!("{old_path}/");
    let mut renamed = Renames::new();
    for entry in &snapshot.entries {
        cancel.check()?;
        if removed.contains(&entry.id) {
            continue;
        }
        let name = &entry.name.display;
        let proposed = if directory {
            if entry.is_directory && name.strip_suffix('/').unwrap_or(name) == old_path {
                format!("{destination}/")
            } else if let Some(remainder) = name.strip_prefix(&old_prefix) {
                // Some formats name a folder without the trailing slash.
                let slash = if entry.is_directory && !remainder.ends_with('/') {
                    "/"
                } else {
                    ""
                };
                format!("{destination}/{remainder}{slash}")
            } else {
                continue;
            }
        } else if id == Some(entry.id) {
            destination.clone()
        } else {
            continue;
        };
        require_renamable(snapshot, entry)?;
        check_staged_length(entry.id, &proposed)?;
        renamed.insert(entry.id, Arc::from(proposed));
    }
    // Staged files inside a renamed folder follow it.
    let mut files = edits.files.clone();
    if directory {
        files.relocate(&old_prefix, &format!("{destination}/"))?;
    } else if staged_target {
        move_staged(&mut files, old_path, &destination)?;
    }
    let files_moved = files != *edits.files;
    // New folders inside a renamed folder follow it.
    let mut relocated = NewFolders::new();
    let mut planned_folders = NewFolders::new();
    for folder in edits.new_folders {
        if directory && let Some(rest) = folder.strip_prefix(&old_prefix) {
            let moved: Arc<str> = Arc::from(format!("{destination}/{rest}"));
            planned_folders.insert(moved.clone());
            relocated.insert(moved);
        } else {
            relocated.insert(folder.clone());
        }
    }
    if renamed.is_empty() && planned_folders.is_empty() && !files_moved && !staged_target {
        return Err(ArchiveError::Unsupported(
            "selected folder no longer exists".into(),
        ));
    }
    if destination == old_path {
        return Ok(PathPlan {
            renamed: Renames::new(),
            new_folders: edits.new_folders.clone(),
            files: edits.files.clone(),
        });
    }
    let mut combined = edits.renamed.clone();
    combined.extend(renamed.clone());
    // A staged file is checked with the other staged files below.
    let reserved = [destination.as_str()];
    let reserved = &reserved[..usize::from(directory || staged_target)];
    let after = ArchiveEdits {
        removed,
        renamed: &combined,
        utf8: edits.utf8,
        archive_comment: edits.archive_comment,
        new_folders: &relocated,
        files: &files,
    };
    validate_names(
        snapshot,
        after,
        Reserved {
            folders: if staged_target { &[] } else { reserved },
            planned: &renamed,
        },
        cancel,
    )?;
    if !staged_target {
        check_reserved_outside(
            snapshot,
            after,
            edits.files,
            reserved,
            &renamed,
            &planned_folders,
            cancel,
        )?;
    }
    check_new_folders(snapshot, after, cancel)?;
    check_staged_files(snapshot, after, cancel)?;
    Ok(PathPlan {
        renamed,
        new_folders: relocated,
        files,
    })
}

/// Plan moving entries and folders into `destination`, an interpreted folder
/// path (empty for the archive root). A folder moves with its directory
/// records and every child. Items already in `destination` stay unchanged;
/// a selection inside another selected folder moves with that folder.
pub fn plan_move(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    targets: &[RenameTarget<'_>],
    destination: &str,
    cancel: &CancellationToken,
) -> Result<PathPlan, ArchiveError> {
    super::capabilities::require_editing()?;
    cancel.check()?;
    snapshot.require(ArchiveCapability::Rename)?;
    let removed = edits.removed;
    let destination = destination.strip_suffix('/').unwrap_or(destination);
    if destination.starts_with('/') || destination.contains("//") {
        return Err(ArchiveError::Unsupported(
            "enter the destination as a folder path inside the archive".into(),
        ));
    }
    if !destination.is_empty() && !edits.folder_exists(snapshot, destination) {
        return Err(ArchiveError::Unsupported(format!(
            "the destination folder {destination} does not exist"
        )));
    }
    // Folder sources by path and file sources by ID, so one pass over the
    // entries finds what moves however large the selection is.
    let mut folders = BTreeMap::<&str, Option<EntryId>>::new();
    let mut files = BTreeMap::<EntryId, &str>::new();
    let mut staged = BTreeSet::<&str>::new();
    for target in targets {
        cancel.check()?;
        let (path, directory, id) = match *target {
            RenameTarget::Entry(id) => {
                let entry = entry_by_id(snapshot, id)?;
                if removed.contains(&id) {
                    return Err(ArchiveError::EntryNotFound(id));
                }
                require_renamable(snapshot, entry)?;
                (&*entry.name.display, entry.is_directory, Some(id))
            }
            RenameTarget::Folder(path) => (path, true, None),
            RenameTarget::Staged(path) => {
                staged.insert(staged_file(&edits, path)?);
                continue;
            }
        };
        let path = if directory {
            path.strip_suffix('/').unwrap_or(path)
        } else {
            path
        };
        if path.is_empty() {
            return Err(ArchiveError::Unsupported(
                "select an archive entry or a named folder".into(),
            ));
        }
        if directory {
            if destination == path
                || destination
                    .strip_prefix(path)
                    .is_some_and(|rest| rest.starts_with('/'))
            {
                return Err(ArchiveError::Unsupported(format!(
                    "the folder {path} cannot be moved into itself"
                )));
            }
            folders.insert(path, id);
        } else if let Some(id) = id {
            files.insert(id, path);
        }
    }
    // A selection inside another selected folder already moves with it.
    let inside_folder = |path: &str| {
        path.match_indices('/')
            .any(|(offset, _)| folders.contains_key(&path[..offset]))
    };
    let top_folders = folders
        .keys()
        .copied()
        .filter(|path| !inside_folder(path))
        .collect::<BTreeSet<_>>();
    files.retain(|_, path| !inside_folder(path));
    staged.retain(|path| !inside_folder(path));
    let moved_path = |path: &str| {
        let basename = path.rsplit_once('/').map_or(path, |(_, name)| name);
        if destination.is_empty() {
            basename.to_owned()
        } else {
            format!("{destination}/{basename}")
        }
    };
    let mut renamed = Renames::new();
    let mut found = BTreeMap::<&str, EntryId>::new();
    for entry in &snapshot.entries {
        cancel.check()?;
        if removed.contains(&entry.id) {
            continue;
        }
        let name = &*entry.name.display;
        let path = name.strip_suffix('/').unwrap_or(name);
        let proposed = if files.contains_key(&entry.id) {
            let moved = moved_path(path);
            (moved != path).then_some(moved)
        } else {
            // The selected folder that contains this entry, or is its record.
            let folder = path
                .match_indices('/')
                .map(|(offset, _)| &path[..offset])
                .chain(std::iter::once(path).filter(|_| entry.is_directory))
                .find(|prefix| top_folders.contains(prefix));
            let Some(folder) = folder else {
                continue;
            };
            found.entry(folder).or_insert(entry.id);
            let moved = moved_path(folder);
            (moved != folder).then(|| format!("{moved}{}", &name[folder.len()..]))
        };
        let Some(proposed) = proposed else {
            continue;
        };
        require_renamable(snapshot, entry)?;
        check_staged_length(entry.id, &proposed)?;
        renamed.insert(entry.id, Arc::from(proposed));
    }
    // A selected folder may exist only as a staged new folder or through
    // staged files.
    let staged_inside = |folder: &str| {
        let prefix = format!("{folder}/");
        edits
            .new_folders
            .iter()
            .chain(edits.files.added.keys())
            .chain(edits.files.copied.keys())
            .any(|path| path.starts_with(&prefix))
    };
    if let Some(missing) = top_folders
        .iter()
        .find(|folder| !found.contains_key(*folder) && !staged_inside(folder))
    {
        return Err(ArchiveError::Unsupported(format!(
            "the folder {missing} no longer exists"
        )));
    }
    // Staged files inside a moved folder move with it.
    let mut staged_files = edits.files.clone();
    for &folder in &top_folders {
        let moved = moved_path(folder);
        if moved != folder {
            staged_files.relocate(&format!("{folder}/"), &format!("{moved}/"))?;
        }
    }
    for &path in &staged {
        let moved = moved_path(path);
        if moved != path {
            move_staged(&mut staged_files, path, &moved)?;
        }
    }
    // New folders inside a moved folder move with it.
    let mut relocated = NewFolders::new();
    let mut planned_folders = NewFolders::new();
    for folder in edits.new_folders {
        let path = folder.strip_suffix('/').unwrap_or(folder);
        let top = path
            .match_indices('/')
            .map(|(offset, _)| &path[..offset])
            .chain(std::iter::once(path))
            .find(|prefix| top_folders.contains(prefix));
        if let Some(top) = top {
            let moved: Arc<str> = Arc::from(format!("{}{}", moved_path(top), &folder[top.len()..]));
            planned_folders.insert(moved.clone());
            relocated.insert(moved);
        } else {
            relocated.insert(folder.clone());
        }
    }
    if renamed.is_empty() && relocated == *edits.new_folders && staged_files == *edits.files {
        return Ok(PathPlan {
            renamed,
            new_folders: relocated,
            files: staged_files,
        });
    }
    // Two moved folders with the same name would merge into one.
    let mut reserved = Vec::new();
    let mut owners = BTreeMap::<String, Option<EntryId>>::new();
    for &folder in &top_folders {
        let moved = moved_path(folder);
        if moved == folder {
            continue;
        }
        let owner = found.get(folder).copied();
        if let Some(&first) = owners.get(&portable_collision_key(&moved)) {
            return Err(match (first, owner) {
                (Some(first), Some(owner)) => collision(&moved, first, owner),
                _ => ArchiveError::Unsupported(format!(
                    "two selected folders would both become {moved}"
                )),
            });
        }
        owners.insert(portable_collision_key(&moved), owner);
        reserved.push(moved);
    }
    let mut combined = edits.renamed.clone();
    combined.extend(renamed.clone());
    let reserved = reserved.iter().map(String::as_str).collect::<Vec<_>>();
    let after = ArchiveEdits {
        removed,
        renamed: &combined,
        utf8: edits.utf8,
        archive_comment: edits.archive_comment,
        new_folders: &relocated,
        files: &staged_files,
    };
    if !renamed.is_empty() {
        validate_names(
            snapshot,
            after,
            Reserved {
                folders: &reserved,
                planned: &renamed,
            },
            cancel,
        )?;
    }
    check_reserved_outside(
        snapshot,
        after,
        edits.files,
        &reserved,
        &renamed,
        &planned_folders,
        cancel,
    )?;
    check_new_folders(snapshot, after, cancel)?;
    check_staged_files(snapshot, after, cancel)?;
    Ok(PathPlan {
        renamed,
        new_folders: relocated,
        files: staged_files,
    })
}

/// Project only display and extraction names. The ordinal, original evidence,
/// provider and source file identity are retained for preview and streaming.
pub fn project_names(
    snapshot: &Arc<ArchiveSnapshot>,
    edits: ArchiveEdits<'_>,
    cancel: &CancellationToken,
) -> Result<Arc<ArchiveSnapshot>, ArchiveError> {
    if edits.renamed.is_empty() && edits.utf8.is_empty() {
        return Ok(snapshot.clone());
    }
    if !edits.renamed.is_empty() {
        snapshot.require(ArchiveCapability::Rename)?;
    }
    if !edits.utf8.is_empty() {
        snapshot.require(ArchiveCapability::ConvertFilenames)?;
    }
    validate_names(snapshot, edits, Reserved::NONE, cancel)?;
    let mut projected = (**snapshot).clone();
    for entry in &mut projected.entries {
        cancel.check()?;
        let id = entry.id;
        if edits.removed.contains(&id) {
            continue;
        }
        let (name, provenance) = if let Some(name) = edits.renamed.get(&id) {
            (&**name, NameProvenance::StagedRename)
        } else if let Some(conversion) = edits.utf8.get(&id) {
            (conversion.name(), NameProvenance::StagedUtf8Conversion)
        } else {
            continue;
        };
        if let Some(link) = snapshot.session.renamed_link(id, name) {
            entry.link = Some(EntryLink::Symbolic {
                target: Some(link),
                directory: None,
                junction: false,
            });
        }
        // IDs and original evidence survive every policy and history transition.
        entry.name = NameResolution {
            display: name.to_string(),
            encoding: Some(FilenameEncoding::Utf8),
            provenance,
            state: NameState::Resolved,
            diagnostics: Vec::new(),
            candidates: snapshot.entries[id as usize].name.candidates.clone(),
            selected_candidate: None,
        };
    }
    Ok(Arc::new(projected))
}

/// Folders that a rename or move gives a new path. No entry outside that
/// plan may end up in them: a folder must not merge into an existing one.
#[derive(Clone, Copy)]
pub(super) struct Reserved<'a> {
    pub folders: &'a [&'a str],
    /// The plan's own renames, which are the folders' contents.
    pub planned: &'a Renames,
}

impl Reserved<'_> {
    pub const NONE: Reserved<'static> = Reserved {
        folders: &[],
        planned: &Renames::new(),
    };
}

pub(super) fn validate_names(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    reserved_folders: Reserved<'_>,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    let limits = ExtractionLimits::default();
    let reserved = reserved_folders
        .folders
        .iter()
        .map(|folder| portable_collision_key(folder))
        .collect::<BTreeSet<_>>();
    // An entry another edit already placed in a reserved folder would merge
    // with the folder this plan moves there.
    let reserved_owner = |key: &str| {
        reserved_folders
            .planned
            .iter()
            .find(|(_, name)| {
                prefixes(name.strip_suffix('/').unwrap_or(name))
                    .any(|(prefix, _)| portable_collision_key(prefix) == key)
            })
            .map(|(&id, _)| id)
    };
    let mut new_nodes = BTreeMap::<String, NewNode<'_>>::new();
    let mut node_bytes = 0_usize;
    let mut node_count = 0_usize;
    for &id in edits.renamed.keys().chain(
        edits
            .utf8
            .keys()
            .filter(|id| !edits.renamed.contains_key(id)),
    ) {
        cancel.check()?;
        let entry = entry_by_id(snapshot, id)?;
        if edits.removed.contains(&id) {
            continue;
        }
        // Full staged names are explicit intent. Resetting the reading policy
        // must not discard them just because the original bytes become unclear.
        require_editable_kind(snapshot, entry)?;
        let conversion = edits.utf8.get(&id);
        let name = edits
            .renamed
            .get(&id)
            .map(|value| &**value)
            .or_else(|| conversion.map(|value| value.name()))
            .expect("entry came from an edit map");
        if let Some(conversion) = conversion {
            conversion.validate(snapshot, id, name, edits.files.replaced.contains_key(&id))?;
        } else {
            snapshot.session.check_rename(id, name)?;
        }
        let path = checked_destination(entry, name, &limits)?;
        let outside_plan = !reserved.is_empty() && !reserved_folders.planned.contains_key(&id);
        for (prefix, leaf) in prefixes(path) {
            cancel.check()?;
            let key = portable_collision_key(prefix);
            if outside_plan && reserved.contains(&key) {
                return Err(collision(prefix, reserved_owner(&key).unwrap_or(id), id));
            }
            let directory = entry.is_directory || !leaf;
            match new_nodes.entry(key) {
                Entry::Occupied(mut found) => {
                    let existing = found.get_mut();
                    if collides(existing, prefix, directory, leaf) {
                        return Err(collision(prefix, existing.owner, id));
                    }
                    existing.explicit |= leaf;
                }
                Entry::Vacant(slot) => {
                    node_count += 1;
                    node_bytes = node_bytes
                        .checked_add(slot.key().len())
                        .ok_or_else(|| ArchiveError::LimitExceeded("rename path index".into()))?;
                    if node_bytes > limits.max_plan_bytes || node_count > limits.max_output_paths {
                        return Err(ArchiveError::LimitExceeded("rename path index".into()));
                    }
                    slot.insert(NewNode {
                        spelling: prefix,
                        owner: id,
                        directory,
                        explicit: leaf,
                    });
                }
            }
        }
    }
    if new_nodes.is_empty() {
        return Ok(());
    }
    for entry in &snapshot.entries {
        cancel.check()?;
        if edits.removed.contains(&entry.id)
            || edits.renamed.contains_key(&entry.id)
            || edits.utf8.contains_key(&entry.id)
        {
            continue;
        }
        let path = entry
            .name
            .display
            .strip_suffix('/')
            .unwrap_or(&entry.name.display);
        for (prefix, leaf) in prefixes(path) {
            cancel.check()?;
            let key = portable_collision_key(prefix);
            let Some(node) = new_nodes.get(&key) else {
                break;
            };
            if reserved.contains(&key) || collides(node, prefix, entry.is_directory || !leaf, leaf)
            {
                return Err(collision(prefix, node.owner, entry.id));
            }
        }
    }
    Ok(())
}

/// Staged copies that [`plan_copy`] adds, to merge into the edits.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CopyPlan {
    /// Copies of entries by new path.
    pub copied: BTreeMap<Arc<str>, EntryId>,
    /// Files staged from disk inside a copied folder, by new path.
    pub added: BTreeMap<Arc<str>, StagedInput>,
    /// Staged new folders inside a copied folder, or a copied folder that is
    /// itself a staged new folder.
    pub new_folders: NewFolders,
    /// The path of each copy at the top of the plan, in the order of the
    /// targets; a folder's path ends in `/`.
    pub top: Vec<Arc<str>>,
}

/// The highest number a copy name takes before the copy is refused.
const MAX_COPY_NUMBER: u32 = 9_999;

/// The name of the `number`th copy of `name`, counting from 1, as the
/// platform file manager names copies: "report copy.txt" and "report copy
/// 2.txt" in Finder, "report - Copy.txt" and "report - Copy (2).txt" in
/// Explorer, "report (copy).txt" and "report (copy 2).txt" elsewhere, close
/// to GNOME Files. A folder name keeps its dots.
pub fn copy_name(name: &str, number: u32, directory: bool) -> String {
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if !directory && dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    match (number, cfg!(target_os = "macos"), cfg!(windows)) {
        (1, true, _) => format!("{stem} copy{extension}"),
        (_, true, _) => format!("{stem} copy {number}{extension}"),
        (1, _, true) => format!("{stem} - Copy{extension}"),
        (_, _, true) => format!("{stem} - Copy ({number}){extension}"),
        (1, _, _) => format!("{stem} (copy){extension}"),
        _ => format!("{stem} (copy {number}){extension}"),
    }
}

/// Plan copies of files and folders into `destination`, an interpreted
/// folder path (empty for the archive root). A folder is copied with its
/// directory records, children, staged new folders and staged files. A
/// copy keeps its name when it is free in `destination`; otherwise, also
/// when pasting into the folder that holds the item, it takes the platform
/// file manager's copy name, numbered until it does not match any item in
/// any case or Unicode form.
pub fn plan_copy(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    targets: &[RenameTarget<'_>],
    destination: &str,
    cancel: &CancellationToken,
) -> Result<CopyPlan, ArchiveError> {
    super::capabilities::require_editing()?;
    cancel.check()?;
    snapshot.require(ArchiveCapability::CopyEntries)?;
    let destination = destination.strip_suffix('/').unwrap_or(destination);
    if destination.starts_with('/') || destination.contains("//") {
        return Err(ArchiveError::Unsupported(
            "enter the destination as a folder path inside the archive".into(),
        ));
    }
    if !destination.is_empty() && !edits.folder_exists(snapshot, destination) {
        return Err(ArchiveError::Unsupported(format!(
            "the destination folder {destination} does not exist"
        )));
    }
    let mut sources = Vec::<(&str, bool, Option<EntryId>)>::new();
    for target in targets {
        cancel.check()?;
        let (path, directory, id) = match *target {
            RenameTarget::Entry(id) => {
                let entry = entry_by_id(snapshot, id)?;
                if edits.removed.contains(&id) {
                    return Err(ArchiveError::EntryNotFound(id));
                }
                require_copyable(snapshot, entry)?;
                (effective_name(entry, &edits), entry.is_directory, Some(id))
            }
            RenameTarget::Folder(path) => (path, true, None),
            RenameTarget::Staged(path) => (staged_file(&edits, path)?, false, None),
        };
        let path = if directory {
            path.strip_suffix('/').unwrap_or(path)
        } else {
            path
        };
        if path.is_empty() {
            return Err(ArchiveError::Unsupported(
                "select an archive entry or a named folder".into(),
            ));
        }
        if directory
            && (destination == path
                || destination
                    .strip_prefix(path)
                    .is_some_and(|rest| rest.starts_with('/')))
        {
            return Err(ArchiveError::Unsupported(format!(
                "the folder {path} cannot be copied into itself"
            )));
        }
        sources.push((path, directory, id));
    }
    // A selection inside another selected folder is copied with it.
    let folders = sources
        .iter()
        .filter(|(_, directory, _)| *directory)
        .map(|(path, ..)| *path)
        .collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    sources.retain(|(path, ..)| {
        !path
            .match_indices('/')
            .any(|(offset, _)| folders.contains(&path[..offset]))
            && seen.insert(*path)
    });
    // Every path of the document, by portable key.
    let mut taken = BTreeSet::<String>::new();
    let mut take = |path: &str| {
        let path = path.strip_suffix('/').unwrap_or(path);
        for (prefix, _) in prefixes(path) {
            taken.insert(portable_collision_key(prefix));
        }
    };
    for entry in &snapshot.entries {
        cancel.check()?;
        if !edits.removed.contains(&entry.id) {
            take(effective_name(entry, &edits));
        }
    }
    for path in edits
        .new_folders
        .iter()
        .chain(edits.files.added.keys())
        .chain(edits.files.copied.keys())
    {
        take(path);
    }
    let limits = ExtractionLimits::default();
    let mut plan = CopyPlan::default();
    // A copy of an entry with a staged replacement copies the replacement,
    // as the document shows it; any other copy is checked as the save
    // writes it.
    let stage = |plan: &mut CopyPlan, path: Arc<str>, id: EntryId| -> Result<(), ArchiveError> {
        if let Some(input) = edits.files.replaced.get(&id) {
            plan.added.insert(path, input.clone());
        } else {
            snapshot
                .session
                .check_copy(id, &path, edits.utf8.get(&id))?;
            plan.copied.insert(path, id);
        }
        Ok(())
    };
    let parent = if destination.is_empty() {
        String::new()
    } else {
        format!("{destination}/")
    };
    // Each selected folder's new prefix, by its old path without the slash.
    let mut copied_folders = BTreeMap::<&str, (String, bool)>::new();
    for (path, directory, id) in sources {
        cancel.check()?;
        let basename = path.rsplit_once('/').map_or(path, |(_, name)| name);
        let new = (0..=MAX_COPY_NUMBER)
            .map(|number| match number {
                0 => format!("{parent}{basename}"),
                _ => format!("{parent}{}", copy_name(basename, number, directory)),
            })
            .find(|candidate| !taken.contains(&portable_collision_key(candidate)))
            .ok_or_else(|| {
                ArchiveError::Unsupported(format!("there is no free name for a copy of {path}"))
            })?;
        validate_archive_path(id.unwrap_or_default(), &new, &limits)?;
        taken.insert(portable_collision_key(&new));
        if directory {
            let new_prefix = format!("{new}/");
            plan.top.push(Arc::from(new_prefix.as_str()));
            copied_folders.insert(path, (new_prefix, false));
            continue;
        }
        let new: Arc<str> = Arc::from(new);
        if let Some(id) = id.or_else(|| edits.files.copied.get(path).copied()) {
            stage(&mut plan, new.clone(), id)?;
        } else if let Some(input) = edits.files.added.get(path) {
            plan.added.insert(new.clone(), input.clone());
        }
        plan.top.push(new);
    }
    // The copy of `path` inside a selected folder, if it is in one. Selected
    // folders do not nest, so at most one holds it. The folder's own record
    // has an empty remainder.
    let any_folders = !copied_folders.is_empty();
    let mut inside = |path: &str| -> Option<String> {
        let trimmed = path.strip_suffix('/').unwrap_or(path);
        path.match_indices('/')
            .map(|(offset, _)| &path[..offset])
            .chain(std::iter::once(trimmed))
            .find_map(|prefix| {
                let (new_prefix, found) = copied_folders.get_mut(prefix)?;
                *found = true;
                let rest = path.get(prefix.len() + 1..).unwrap_or("");
                Some(format!("{new_prefix}{rest}"))
            })
    };
    if any_folders {
        for entry in &snapshot.entries {
            cancel.check()?;
            if edits.removed.contains(&entry.id) {
                continue;
            }
            let Some(copy) = inside(effective_name(entry, &edits)) else {
                continue;
            };
            require_copyable(snapshot, entry)?;
            check_staged_length(entry.id, &copy)?;
            stage(&mut plan, Arc::from(copy), entry.id)?;
        }
        for folder in edits.new_folders {
            if let Some(copy) = inside(folder) {
                plan.new_folders.insert(Arc::from(copy));
            }
        }
        for (staged, input) in &edits.files.added {
            if let Some(copy) = inside(staged) {
                plan.added.insert(Arc::from(copy), input.clone());
            }
        }
        for (staged, &id) in &edits.files.copied {
            if let Some(copy) = inside(staged) {
                stage(&mut plan, Arc::from(copy), id)?;
            }
        }
    }
    if let Some((path, _)) = copied_folders.iter().find(|(_, (_, found))| !found) {
        return Err(ArchiveError::Unsupported(format!(
            "the folder {path} no longer exists"
        )));
    }
    let mut files = edits.files.clone();
    files.copied.extend(plan.copied.clone());
    files.added.extend(plan.added.clone());
    let mut new_folders = edits.new_folders.clone();
    new_folders.extend(plan.new_folders.iter().cloned());
    let after = ArchiveEdits {
        files: &files,
        new_folders: &new_folders,
        ..edits
    };
    check_new_folders(snapshot, after, cancel)?;
    check_staged_files(snapshot, after, cancel)?;
    Ok(plan)
}

/// Whether a save of this format writes encrypted entries anew: files that
/// replace them, and copies. One that only keeps them as they are refuses
/// both.
pub(super) fn rewrites_encrypted(snapshot: &ArchiveSnapshot) -> bool {
    snapshot
        .capabilities
        .supports(ArchiveCapability::ChangePassword)
}

fn require_copyable(snapshot: &ArchiveSnapshot, entry: &ArchiveEntry) -> Result<(), ArchiveError> {
    if !snapshot.renames_kind(entry.kind) {
        return Err(ArchiveError::Unsupported(format!(
            "{} is not a regular file or folder and cannot be copied",
            entry.name.display
        )));
    }
    if entry.name.state != NameState::Resolved {
        return Err(ArchiveError::FilenameEncodingRequired(vec![entry.id]));
    }
    if entry.encrypted && !rewrites_encrypted(snapshot) {
        return Err(ArchiveError::Unsupported(format!(
            "{} is encrypted and cannot be copied",
            entry.name.display
        )));
    }
    Ok(())
}

fn entry_by_id(snapshot: &ArchiveSnapshot, id: EntryId) -> Result<&ArchiveEntry, ArchiveError> {
    snapshot.entry(id).ok_or(ArchiveError::EntryNotFound(id))
}

fn require_renamable(snapshot: &ArchiveSnapshot, entry: &ArchiveEntry) -> Result<(), ArchiveError> {
    require_editable_kind(snapshot, entry)?;
    if entry.name.state != NameState::Resolved {
        return Err(ArchiveError::FilenameEncodingRequired(vec![entry.id]));
    }
    Ok(())
}

fn require_editable_kind(
    snapshot: &ArchiveSnapshot,
    entry: &ArchiveEntry,
) -> Result<(), ArchiveError> {
    if !snapshot.renames_kind(entry.kind) {
        return Err(ArchiveError::Unsupported(
            "only regular files and folders can be renamed".into(),
        ));
    }
    Ok(())
}

fn checked_destination<'a>(
    entry: &ArchiveEntry,
    name: &'a str,
    limits: &ExtractionLimits,
) -> Result<&'a str, ArchiveError> {
    let path = if entry.is_directory {
        name.strip_suffix('/')
            .ok_or_else(|| ArchiveError::UnsafeEntryPath {
                entry_id: entry.id,
                reason: "renamed folder must end in a slash".into(),
            })?
    } else {
        name
    };
    validate_archive_path(entry.id, path, limits)?;
    Ok(path)
}

/// Refuse a staged name longer than a portable path before it is kept, so
/// the names one edit stages take at most a path's length for each entry
/// of the opened listing, however many entries the edit renames. The path
/// rules check the rest of the name with the other staged names.
fn check_staged_length(id: EntryId, name: &str) -> Result<(), ArchiveError> {
    if name.strip_suffix('/').unwrap_or(name).len() > ExtractionLimits::default().max_path_bytes {
        return Err(ArchiveError::UnsafeEntryPath {
            entry_id: id,
            reason: "empty path or path exceeds the extraction length limit".into(),
        });
    }
    Ok(())
}

pub(super) fn prefixes(path: &str) -> impl Iterator<Item = (&str, bool)> {
    path.match_indices('/')
        .map(|(offset, _)| (&path[..offset], false))
        .chain(std::iter::once((path, true)))
}

struct NewNode<'a> {
    spelling: &'a str,
    owner: EntryId,
    directory: bool,
    explicit: bool,
}

fn collides(node: &NewNode<'_>, spelling: &str, directory: bool, explicit: bool) -> bool {
    node.spelling != spelling || !node.directory || !directory || (node.explicit && explicit)
}

fn collision(path: &str, first: EntryId, second: EntryId) -> ArchiveError {
    ArchiveError::PathCollision {
        path: path.into(),
        entries: vec![first, second],
    }
}
