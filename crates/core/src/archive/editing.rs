use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::sync::Arc;

use super::extraction::{portable_collision_key, validate_portable_path};
use super::{
    ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveLimits, ArchiveSnapshot,
    CancellationToken, EntryId, EntryKind, ExtractionLimits, FilenameEncoding, NameProvenance,
    NameResolution, NameState,
};

pub type Renames = BTreeMap<EntryId, Arc<str>>;

#[derive(Clone, Copy)]
pub struct ArchiveEdits<'a> {
    pub removed: &'a BTreeSet<EntryId>,
    pub renamed: &'a Renames,
}

#[derive(Clone, Copy)]
pub enum RenameTarget<'a> {
    Entry(EntryId),
    /// An interpreted folder path, optionally ending in one slash.
    Folder(&'a str),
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
    cancel.check()?;
    snapshot.require(ArchiveCapability::Rename)?;
    let (old_path, directory, id) = match target {
        RenameTarget::Entry(id) => {
            let entry = entry_by_id(snapshot, id)?;
            if removed.contains(&id) {
                return Err(ArchiveError::EntryNotFound(id));
            }
            require_renamable(entry)?;
            (&*entry.name.display, entry.is_directory, Some(id))
        }
        RenameTarget::Folder(path) => (path, true, None),
    };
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
    let mut bytes = 0_usize;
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
                format!("{destination}/{remainder}")
            } else {
                continue;
            }
        } else if id == Some(entry.id) {
            destination.clone()
        } else {
            continue;
        };
        require_renamable(entry)?;
        charge_names(&mut bytes, proposed.len())?;
        renamed.insert(entry.id, Arc::from(proposed));
    }
    if renamed.is_empty() {
        return Err(ArchiveError::Unsupported(
            "selected folder no longer exists".into(),
        ));
    }
    if destination == old_path {
        return Ok(Renames::new());
    }
    validate_names(
        snapshot,
        ArchiveEdits {
            removed,
            renamed: &renamed,
        },
        directory.then_some(destination.as_str()),
        cancel,
    )?;
    Ok(renamed)
}

/// Project only display and extraction names. The ordinal, original evidence,
/// provider and source file identity are retained for preview and streaming.
pub fn project_names(
    snapshot: &Arc<ArchiveSnapshot>,
    edits: ArchiveEdits<'_>,
    cancel: &CancellationToken,
) -> Result<Arc<ArchiveSnapshot>, ArchiveError> {
    if edits.renamed.is_empty() {
        return Ok(snapshot.clone());
    }
    snapshot.require(ArchiveCapability::Rename)?;
    validate_names(snapshot, edits, None, cancel)?;
    let mut projected = (**snapshot).clone();
    for (&id, name) in edits.renamed {
        cancel.check()?;
        if edits.removed.contains(&id) {
            continue;
        }
        // Validation above proved the ordinal is valid for this snapshot.
        projected.entries[id as usize].name = NameResolution {
            display: name.to_string(),
            encoding: Some(FilenameEncoding::Utf8),
            provenance: NameProvenance::StagedRename,
            state: NameState::Resolved,
            diagnostics: Vec::new(),
            candidates: snapshot.entries[id as usize].name.candidates.clone(),
            selected_candidate: None,
        };
    }
    Ok(Arc::new(projected))
}

pub(super) fn validate_names(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    reserved_folder: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    let limits = ExtractionLimits::default();
    let reserved = reserved_folder.map(portable_collision_key);
    let mut new_nodes = BTreeMap::<String, NewNode<'_>>::new();
    let mut names_bytes = 0_usize;
    let mut node_bytes = 0_usize;
    let mut node_count = 0_usize;
    for (&id, name) in edits.renamed {
        cancel.check()?;
        let entry = entry_by_id(snapshot, id)?;
        if edits.removed.contains(&id) {
            continue;
        }
        require_renamable(entry)?;
        snapshot.session.check_rename(id, name)?;
        let path = checked_destination(entry, name, &limits)?;
        charge_names(&mut names_bytes, name.len())?;
        for (prefix, leaf) in prefixes(path) {
            cancel.check()?;
            let key = portable_collision_key(prefix);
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
        if edits.removed.contains(&entry.id) || edits.renamed.contains_key(&entry.id) {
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
            if reserved.as_ref() == Some(&key)
                || collides(node, prefix, entry.is_directory || !leaf, leaf)
            {
                return Err(collision(prefix, node.owner, entry.id));
            }
        }
    }
    Ok(())
}

fn entry_by_id(snapshot: &ArchiveSnapshot, id: EntryId) -> Result<&ArchiveEntry, ArchiveError> {
    snapshot.entry(id).ok_or(ArchiveError::EntryNotFound(id))
}

fn require_renamable(entry: &ArchiveEntry) -> Result<(), ArchiveError> {
    if !matches!(entry.kind, EntryKind::File | EntryKind::Directory) {
        return Err(ArchiveError::Unsupported(
            "only regular files and folders can be renamed".into(),
        ));
    }
    if entry.name.state != NameState::Resolved {
        return Err(ArchiveError::FilenameEncodingRequired(vec![entry.id]));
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
    validate_portable_path(entry.id, path, limits)?;
    Ok(path)
}

fn charge_names(bytes: &mut usize, added: usize) -> Result<(), ArchiveError> {
    *bytes = bytes
        .checked_add(added)
        .filter(|total| *total as u64 <= ArchiveLimits::default().max_metadata_bytes)
        .ok_or_else(|| {
            ArchiveError::LimitExceeded("staged names exceed the metadata limit".into())
        })?;
    Ok(())
}

fn prefixes(path: &str) -> impl Iterator<Item = (&str, bool)> {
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
