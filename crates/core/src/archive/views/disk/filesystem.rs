//! An image supplies names and extents only. The regular extraction plan
//! owns destination checks, file creation and collision handling.
use super::super::super::{
    ArchiveEntry, ArchiveError, EntryKind, FormatDetail, ModifiedTime, NameProvenance, NameState,
};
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

/// Stored name bytes as one component of a path. Bytes that are no UTF-8
/// text, and those that no name can have, are spelled as `\xNN`; the name is
/// not valid then.
pub(super) fn component(raw: &[u8]) -> (String, bool) {
    fn escape(text: &mut String, bytes: &[u8]) {
        for byte in bytes {
            text.push_str(&format!("\\x{byte:02x}"));
        }
    }
    let mut text = String::with_capacity(raw.len());
    if matches!(raw, b"." | b"..") {
        escape(&mut text, raw);
        return (text, false);
    }
    let mut valid = !raw.is_empty();
    for chunk in raw.utf8_chunks() {
        for character in chunk.valid().chars() {
            if matches!(character, '/' | '\0') {
                valid = false;
                escape(&mut text, &[character as u8]);
            } else {
                text.push(character);
            }
        }
        valid &= chunk.invalid().is_empty();
        escape(&mut text, chunk.invalid());
    }
    if text.is_empty() {
        text.push_str("unnamed");
    }
    (text, valid)
}

/// Say on `row` that its stored name is not the one that is shown.
pub(super) fn mark_name(row: &mut ArchiveEntry) {
    row.name.state = NameState::Invalid;
    row.name.provenance = NameProvenance::EscapedBytes;
    row.name.diagnostics = vec!["The stored name is not valid text.".into()];
}
