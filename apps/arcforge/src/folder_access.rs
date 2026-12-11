//! The folders the user lets an edition in the App Sandbox of macOS use:
//! the system's bookmarks behind the core's [`Access`]. The panel that asks
//! for a folder is in `platform.rs`.

use std::io;
use std::path::Path;

use arcforge_core::BuildVariant;
use arcforge_core::access::{ACCESS_FILE, Access, Sandbox, Started};
use arcforge_platform_macos::{create_bookmark, start_bookmark};
use arcforge_ui_egui::ArchiveWorkspace;

struct Bookmarks;

impl Sandbox for Bookmarks {
    fn bookmark(&self, path: &Path) -> io::Result<Vec<u8>> {
        create_bookmark(path)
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

/// Keep the bookmarks beside `settings`. The other editions can use every
/// folder the user can, so nothing changes for them.
pub(crate) fn install(workspace: &mut ArchiveWorkspace, settings: Option<&Path>) {
    if BuildVariant::CURRENT.is_sandboxed() {
        let file = settings.map(|settings| settings.with_file_name(ACCESS_FILE));
        workspace.set_folder_access(Access::sandboxed(Bookmarks, file));
    }
}
