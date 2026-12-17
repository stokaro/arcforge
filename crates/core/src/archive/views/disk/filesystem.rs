//! An image supplies names and extents only. The regular extraction plan
//! owns destination checks, file creation and collision handling.
use super::super::super::{ArchiveError, EntryKind, FormatDetail, ModifiedTime};
use super::super::index::{Index, Piece, bad};

pub(super) fn path(parent: &str, name: &str) -> Result<String, ArchiveError> {
    if name.contains(['\\', ':']) {
        return Err(bad("invalid filesystem name component"));
    }
    unix_path(parent, name)
}

// Backslashes and colons are ordinary Unix filename bytes. Extraction
// checks portability separately, after the user has chosen the files.
pub(super) fn unix_path(parent: &str, name: &str) -> Result<String, ArchiveError> {
    if name.is_empty() || matches!(name, "." | "..") || name.contains(['/', '\0']) {
        return Err(bad("invalid filesystem name component"));
    }
    if parent.len().saturating_add(name.len()).saturating_add(1) > 4096 {
        return Err(ArchiveError::Unsupported(
            "ArcForge reads image paths of up to 4095 bytes.".into(),
        ));
    }
    Ok(if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    })
}

pub(super) struct Node<'a> {
    pub path: String,
    pub original: &'a [u8],
    pub at: u64,
    pub directory: bool,
    pub time: ModifiedTime,
    pub modified: Option<String>,
    pub details: Vec<FormatDetail>,
}
impl Node<'_> {
    pub fn publish(self, ix: &mut Index<'_>, parts: Vec<Piece>) -> Result<(), ArchiveError> {
        if self.directory && !parts.is_empty() {
            return Err(bad("a directory cannot have file contents"));
        }
        let id = ix.add(self.path, self.original, self.at, parts, self.details)?;
        let row = ix.row_mut(id);
        if self.directory {
            row.kind = EntryKind::Directory;
            row.is_directory = true;
        }
        row.modified = self.modified;
        row.modified_time = self.time;
        Ok(())
    }
}
