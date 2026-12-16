//! The folders the user lets an edition in the App Sandbox of macOS use:
//! the system's bookmarks behind the core's [`Access`]. The panel that asks
//! for a folder is in `platform.rs`.

use std::io;
use std::path::Path;

use arcforge_core::BuildVariant;
use arcforge_core::access::{Access, BookmarkAccess, Sandbox, Started};
use arcforge_platform_macos::{create_bookmark, start_bookmark};
use arcforge_ui_egui::ArchiveWorkspace;

struct Bookmarks;

impl Sandbox for Bookmarks {
    fn bookmark(&self, path: &Path, access: BookmarkAccess) -> io::Result<Vec<u8>> {
        create_bookmark(path, access == BookmarkAccess::ReadOnly)
    }

    fn start(&self, bookmark: &[u8]) -> io::Result<Started> {
        let access = start_bookmark(bookmark)?;
        Ok(Started {
            path: access.path().to_owned(),
            stale: access.is_stale(),
            stop: Box::new(move || drop(access)),
        })
    }
}

/// Install the App Sandbox bookmark stores.
pub(crate) fn install(workspace: &mut ArchiveWorkspace, settings: Option<&Path>) {
    if BuildVariant::CURRENT.is_sandboxed() {
        workspace.set_folder_access(Access::sandboxed_for_settings(Bookmarks, settings));
    }
}
