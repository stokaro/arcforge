//! Temporary work that a running desktop session owns, and its recovery
//! after a crash (#39).
//!
//! Every file ArcForge hands to another application lives under one private
//! recovery root in the system's temporary folder, `arcforge-<uid>` on macOS
//! and Linux and `arcforge-sessions` on Windows. The root and everything in
//! it are accessible only to the current user: mode 0700 on macOS and
//! Linux, with inherited ACL entries cleared on macOS, and on Windows a
//! protected access list that grants only the current user, inherited by
//! what is created inside.
//!
//! ```text
//! <recovery root>/
//!   session-<32 hex digits>/   one per running process
//!     session.lock             locked for the life of the process
//!     session.json             ownership marker, written after the lock
//!     copy-<n>/                one per temporary copy
//!       copy.json              recovery record, written after the payload
//!       entry/<archive path>   the file the other application opens
//!     work-<n>/                a private folder of another component,
//!       work.json              such as a spool; its purpose and whether
//!                              it may hold decrypted data
//!     save-<n>.json            a save in progress: the archive it writes
//!                              and its stage folder beside that archive
//! ```
//!
//! A transfer folder (`work-<n>` with purpose `transfer`) holds archive
//! items cut or copied for other windows and applications; its layout is
//! in the `transfer` module (#55).
//!
//! A session is active while its lock is held. The system releases the lock
//! when the process ends, however it ends, so a later session can tell an
//! abandoned session from a running one without trusting a process ID that
//! may have been reused. The marker records the process ID, when the
//! session started, the user and a random session ID; a startup scan never
//! touches a session whose marker names another user or another session,
//! whose lock is held, or whose path is a link.
//!
//! A copy of an entry of an encrypted archive, or of any entry of an archive
//! whose names are encrypted, is sensitive. Its record holds the archive's
//! path, the entry's ID and the document generation, never the password
//! and never the entry's name. The payload itself keeps the entry's name,
//! so the other application can recognize its type; it is inside the
//! private root and is never listed by name in a recovery prompt.
//!
//! A save stages its archive beside the archive it writes, on the same
//! volume, so the stage is outside the root; its record in the session
//! folder lets the scan find it (see the `save` module).

mod copy;
mod folder;
mod private;
mod save;
mod scan;
mod session;
#[cfg(test)]
mod tests;
mod transfer;

#[cfg(all(test, target_os = "macos"))]
pub(in crate::archive) use copy::copy_into_place;
pub use copy::{
    CopyOptions, CopyOrigin, CopyState, EditorCopy, EditorVersion, Released, RemoveFailure,
    Sensitivity, TemporaryCopy, Unkept, Unremoved, record_editor_save,
};
pub(super) use folder::process_storage;
pub use folder::{PrivateFolder, end_process_session, process_session, use_process_root};
#[cfg(not(target_os = "macos"))]
pub(crate) use save::dir_identity;
pub(in crate::archive) use save::file_identity;
pub(in crate::archive) use save::journal_session;
pub use save::{FoundSave, SaveJournal};
#[cfg(test)]
pub(in crate::archive) use save::{crash, journal_into};
pub(in crate::archive) use scan::RecoverySaveMarker;
pub use scan::{
    AbandonedSession, FoundCopy, FoundState, Recovered, RecoveredEditorEdit, RecoveryScan,
    ScanLimits, StaleSpools,
};
#[cfg(test)]
pub(in crate::archive) use session::end_session;
pub use session::{Reserved, Session, SessionError, in_recovery_root, plain_path, recovery_root};
pub use transfer::{
    Imported, ImportedTicket, Moved, Outgoing, Ticket, TicketState, clipboard_key, import,
};

/// The format of `session.json` and `copy.json`. A record of another format
/// is never taken as one of this version's.
const RECORD_FORMAT: u32 = 1;

// Explorer can report completion shortly before releasing its last handle.
#[cfg(windows)]
const TRANSFER_RETRY_MS: [u64; 7] = [25, 50, 100, 200, 400, 800, 1_000];

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Milliseconds since the Unix epoch, for records.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}
