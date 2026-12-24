//! What someone should know before they change an archive that another
//! program relies on, as an app relies on its ASAR archive (#1039). The
//! desktop app and `afc` say the same.

use serde::Serialize;

use super::{ArchiveEdits, ArchiveSnapshot, Publication};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ChangeWarning {
    /// What an alert before the first save over the archive says.
    pub question: String,
    /// The rest of that alert, and what the review of the first Save As says.
    /// A program that does not ask says it before it saves over the archive.
    pub detail: String,
    /// What a report says after a save over the archive. The advice of
    /// `detail` would come too late there.
    pub replaced: String,
    /// What to say of a save to another file, which leaves the archive as it
    /// is.
    pub copied: String,
}

impl ChangeWarning {
    /// What to say before a save.
    pub fn before(&self, publication: Publication) -> &str {
        match publication {
            Publication::ReplaceSource => &self.detail,
            Publication::NewFile | Publication::ReplaceExisting => &self.copied,
        }
    }

    /// What the report of a save says.
    pub fn after(&self, publication: Publication) -> &str {
        match publication {
            Publication::ReplaceSource => &self.replaced,
            Publication::NewFile | Publication::ReplaceExisting => &self.copied,
        }
    }
}

impl ArchiveSnapshot {
    /// The warning to give before a save changes this archive, if there is
    /// one for its format.
    pub fn change_warning(&self) -> Option<ChangeWarning> {
        let name = self.path().file_name()?.to_string_lossy();
        self.session.change_warning(&name)
    }

    /// What to say about the files that `edits` add or replace, such as one
    /// that is too large for the programs that use the archive. The review of
    /// a save has the same sentences.
    pub fn input_warnings(&self, edits: ArchiveEdits<'_>) -> Vec<String> {
        self.session.input_warnings(edits)
    }
}
