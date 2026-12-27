//! An image supplies names and extents only. The regular extraction plan
//! owns destination checks, file creation and collision handling.
use super::super::super::{ArchiveError, EntryId, EntryKind, FormatDetail, ModifiedTime};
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
    pub fn publish(self, ix: &mut Index<'_>, parts: Vec<Piece>) -> Result<EntryId, ArchiveError> {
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
        Ok(id)
    }
}

/// Why one item of a volume cannot be read. The other items can.
#[derive(Clone, Debug)]
pub(super) struct Problem {
    pub reason: String,
    /// The data contradicts itself, rather than being of a kind that
    /// ArcForge does not read.
    pub damaged: bool,
}

impl Problem {
    pub fn unsupported(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            damaged: false,
        }
    }

    /// The problem in `error`, unless the whole operation has to end: it was
    /// canceled, a limit was reached or the file cannot be read.
    pub fn of(error: ArchiveError) -> Result<Self, ArchiveError> {
        match error {
            ArchiveError::InvalidArchive(text) => {
                let text = text.strip_prefix("Invalid file layout: ").unwrap_or(&text);
                Ok(Self {
                    reason: format!("Damaged: {text}."),
                    damaged: true,
                })
            }
            ArchiveError::Unsupported(reason) => Ok(Self::unsupported(reason)),
            error => Err(error),
        }
    }

    pub fn piece(self, size: Option<u64>) -> Piece {
        Piece::NotRead {
            reason: self.reason,
            size,
            damaged: self.damaged,
        }
    }
}

/// Keep the problem of one item apart from what ends the operation.
pub(super) fn apart<T>(
    result: Result<T, ArchiveError>,
) -> Result<Result<T, Problem>, ArchiveError> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(error) => Problem::of(error).map(Err),
    }
}

/// Stored name bytes as one component of a path, and whether the name is as
/// it is stored. “�” stands for each byte that is no UTF-8 text or that
/// no name can have. Such a name never stops the list or an extraction, which
/// gives two files with the same name a number.
pub(super) fn component(raw: &[u8]) -> (String, bool) {
    const NONE: char = char::REPLACEMENT_CHARACTER;
    if matches!(raw, b"" | b"." | b"..") {
        return (NONE.to_string().repeat(raw.len().max(1)), false);
    }
    let text = String::from_utf8_lossy(raw);
    if text.as_bytes() == raw && !text.contains(['/', '\0']) {
        return (text.into_owned(), true);
    }
    (text.replace(['/', '\0'], &NONE.to_string()), false)
}

/// Say how many names are not shown as they are stored, in `encoding`.
pub(super) fn note_names(ix: &mut Index<'_>, count: u64, encoding: &str) {
    if count > 0 {
        let names = match count {
            1 => "One name is".to_owned(),
            n => format!("{n} names are"),
        };
        ix.note(format!(
            "{names} not {encoding}. ArcForge shows “\u{FFFD}” for each byte that it cannot read."
        ));
    }
}

/// A name that is text already, as one component of a path. See [`component`].
pub(in crate::archive::views) fn text_component(name: &str) -> String {
    const NONE: &str = "\u{FFFD}";
    if matches!(name, "" | "." | "..") {
        return NONE.repeat(name.len().max(1));
    }
    name.replace(['/', '\0'], NONE)
}

/// Say that names in a folder can be missing. `entry` is the one of the
/// folder; the top folder has none.
pub(super) fn damaged_folder(ix: &mut Index<'_>, path: &str, entry: Option<EntryId>, reason: &str) {
    let name = if path.is_empty() {
        "The top folder of the volume".to_owned()
    } else {
        format!("The folder “{path}”")
    };
    ix.damaged(format!(
        "{name} is damaged, and names in it can be missing: {reason}."
    ));
    if let Some(id) = entry {
        ix.row_mut(id).warnings.push(format!(
            "The folder is damaged, and names in it can be missing: {reason}."
        ));
    }
}

/// Say that `count` items of a folder are not listed, because their paths are
/// too long.
pub(super) fn long_paths(
    ix: &mut Index<'_>,
    folder: Option<EntryId>,
    count: u64,
) -> Result<(), ArchiveError> {
    let Some(id) = folder else {
        return Ok(());
    };
    let reason = format!(
        "{count} items in this folder are not listed, because their paths are longer than 4095 bytes."
    );
    ix.not_read(id, reason, false)
}
