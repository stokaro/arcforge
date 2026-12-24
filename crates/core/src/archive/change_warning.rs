//! What someone should know before they change an archive that another
//! program relies on, as an app relies on its ASAR archive (#1039). The
//! desktop app and `afc` say the same.

use serde::Serialize;

use super::ArchiveSnapshot;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ChangeWarning {
    /// What an alert before the first save over the archive says.
    pub question: String,
    /// The rest of that alert, and what the review of the first Save As says.
    pub detail: String,
    /// What a program that does not ask says.
    pub notice: String,
}

impl ArchiveSnapshot {
    /// The warning to give before a save changes this archive, if there is
    /// one for its format.
    pub fn change_warning(&self) -> Option<ChangeWarning> {
        let name = self.path().file_name()?.to_string_lossy();
        self.session.change_warning(&name)
    }
}
