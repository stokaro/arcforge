//! Lossless subset of the Midnight Commander extfs listing grammar.

use std::collections::{BTreeMap, HashSet};
use std::io::Write;

use super::extraction::portable_collision_key;
use super::inventory::mc_view_revision;
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryId,
    EntryKind, NameState,
};

enum Record {
    Directory { explicit: bool },
    File { id: EntryId, size: u64 },
}

/// Complete, validated view before a single byte is emitted to MC. The
/// user entered the archive in Midnight Commander and waits for it, so the
/// view has no count or size limit of its own: it holds each path and its
/// folded form, and grows with the listing the open already holds (#543).
pub struct McArchiveTree {
    records: BTreeMap<String, Record>,
    revision: String,
}

impl McArchiveTree {
    pub fn inspect(
        snapshot: &ArchiveSnapshot,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        snapshot.require(ArchiveCapability::List)?;
        // The view checks one file for changes between callbacks, so a
        // set of volumes could change under it unseen.
        if snapshot.source_files().len() > 1 {
            return Err(invalid("a split archive has volumes the view cannot watch"));
        }
        snapshot.session.verify_metadata(limits, cancel)?;
        let mut records = BTreeMap::new();
        let mut aliases = HashSet::new();
        for entry in &snapshot.entries {
            cancel.check()?;
            if entry.name.state != NameState::Resolved || entry.encrypted {
                return Err(invalid(
                    "resolve the filename encoding first and use direct extraction for encrypted entries",
                ));
            }
            let (path, record) = match entry.kind {
                EntryKind::Directory => (
                    entry
                        .name
                        .display
                        .strip_suffix('/')
                        .unwrap_or(&entry.name.display),
                    Record::Directory { explicit: true },
                ),
                EntryKind::File
                    if entry.size <= i64::MAX as u64
                        && matches!(entry.compression_method, 0 | 8) =>
                {
                    (
                        entry.name.display.as_str(),
                        Record::File {
                            id: entry.id,
                            size: entry.size,
                        },
                    )
                }
                _ => {
                    return Err(invalid(
                        "only supported regular files and directories can be represented",
                    ));
                }
            };
            validate(path)?;
            if matches!(record, Record::File { .. }) {
                validate_copyout_leaf(path)?;
            }
            for (separator, _) in path.match_indices('/') {
                add(
                    &mut records,
                    &mut aliases,
                    &path[..separator],
                    Record::Directory { explicit: false },
                )?;
            }
            add(&mut records, &mut aliases, path, record)?;
        }
        Ok(Self {
            records,
            revision: mc_view_revision(snapshot)?,
        })
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn file_entry(&self, path: &str) -> Result<EntryId, ArchiveError> {
        match self.records.get(path) {
            Some(Record::File { id, .. }) => Ok(*id),
            _ => Err(invalid(
                "the exact requested member is missing or is a directory",
            )),
        }
    }

    pub fn write_list(
        &self,
        output: &mut dyn Write,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        for (path, item) in &self.records {
            cancel.check()?;
            let (mode, size) = match item {
                Record::Directory { .. } => ("dr-xr-xr-x", 0),
                Record::File { size, .. } => ("-r--r--r--", *size),
            };
            writeln!(output, "{mode} 1 0 0 {size} Jan  1  1980 {path}")?;
        }
        output.flush()?;
        Ok(())
    }
}

fn validate(path: &str) -> Result<(), ArchiveError> {
    if path.len() > 4096
        || path.ends_with('\\')
        || path.contains(" -> ")
        || path.chars().any(char::is_control)
    {
        return Err(invalid(
            "a member contains an ambiguous or overlong listing name",
        ));
    }
    for (depth, component) in path.split('/').enumerate() {
        if depth >= 64
            || component.len() > 255
            || component.ends_with('\\')
            || component.starts_with(char::is_whitespace)
            || component.starts_with("#enc:")
            || matches!(component, "" | "." | "..")
        {
            return Err(invalid(
                "a member contains an ambiguous or overlong path component",
            ));
        }
    }
    Ok(())
}

fn validate_copyout_leaf(path: &str) -> Result<(), ArchiveError> {
    // MC 4.8.33's vfs_mkstemps retains this ASCII subset until '#'. Its
    // extfs prefix and random field use 11 bytes of a 255-byte component.
    let basename = path.rsplit('/').next().expect("validated path");
    let suffix = basename
        .bytes()
        .take_while(|&b| b != b'#')
        .filter(|b| b.is_ascii_alphanumeric() || b".-_@".contains(b))
        .count();
    if suffix > 244 {
        return Err(invalid(
            "a member cannot fit Midnight Commander's temporary filename",
        ));
    }
    Ok(())
}

fn add(
    records: &mut BTreeMap<String, Record>,
    aliases: &mut HashSet<String>,
    path: &str,
    record: Record,
) -> Result<(), ArchiveError> {
    if let Some(old) = records.get_mut(path) {
        if let (Record::Directory { explicit: prior }, Record::Directory { explicit: next }) =
            (old, record)
            && !(*prior && next)
        {
            *prior |= next;
            return Ok(());
        }
        return Err(invalid(
            "duplicate members or a file and directory share one path",
        ));
    }
    let alias = portable_collision_key(path);
    if !aliases.insert(alias) {
        return Err(invalid(
            "names collide after case folding or Unicode normalization",
        ));
    }
    records.insert(path.into(), record);
    Ok(())
}

fn invalid(reason: &str) -> ArchiveError {
    ArchiveError::Unsupported(format!(
        "Midnight Commander cannot open this view: {reason}. Use ArcForge direct extraction."
    ))
}
