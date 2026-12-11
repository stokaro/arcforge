//! What a program gets on its standard input: one JSON document with the
//! paths and facts of the operation. It never has a password, a name from
//! inside an archive, or anything an archive chose.

use std::path::{Path, PathBuf};

use serde::{Serialize, Serializer};

use super::plan::PostActionOperation;
use crate::archive::inventory;

/// The version of the document. New fields do not change it.
pub(super) const CONTEXT_VERSION: u32 = 1;

#[derive(Debug, Serialize)]
pub(super) struct Context<'a> {
    kind: &'static str,
    version: u32,
    operation: PostActionOperation,
    /// The archives that were written, or the one that was extracted.
    archives: Vec<ArchiveContext<'a>>,
    #[serde(serialize_with = "path")]
    result: &'a Path,
    /// The files and folders that were put into the archive, or the files
    /// of the archive that was extracted. They are still at their places.
    #[serde(serialize_with = "inventory::native_paths")]
    sources: &'a [PathBuf],
}

#[derive(Debug, Serialize)]
struct ArchiveContext<'a> {
    #[serde(serialize_with = "path")]
    path: &'a Path,
    /// Every file of a set, in order; the archive itself for one file.
    #[serde(serialize_with = "inventory::native_paths")]
    files: &'a [PathBuf],
    /// Whether some of its entries are encrypted.
    encrypted: bool,
}

/// One archive of the operation, as a program and a report name it.
#[derive(Clone, Debug)]
pub(super) struct ArchiveFiles {
    pub path: PathBuf,
    pub files: Vec<PathBuf>,
    pub encrypted: bool,
}

fn path<S: Serializer>(path: &&Path, serializer: S) -> Result<S::Ok, S::Error> {
    inventory::native_path(path, serializer)
}

impl<'a> Context<'a> {
    pub fn new(
        operation: PostActionOperation,
        archives: &'a [ArchiveFiles],
        result: &'a Path,
        sources: &'a [PathBuf],
    ) -> Self {
        Self {
            kind: "arcforge.post_action_context",
            version: CONTEXT_VERSION,
            operation,
            archives: archives
                .iter()
                .map(|archive| ArchiveContext {
                    path: &archive.path,
                    files: &archive.files,
                    encrypted: archive.encrypted,
                })
                .collect(),
            result,
            sources,
        }
    }

    pub fn to_json(&self) -> String {
        // Only text, numbers and flags, which always have a JSON form.
        let mut text = serde_json::to_string(self).unwrap_or_default();
        text.push('\n');
        text
    }
}
