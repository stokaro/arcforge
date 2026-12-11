//! The Trash without AppKit, for programs that have no interface.

use std::path::{Path, PathBuf};

use objc2_foundation::{NSFileManager, NSURL};

/// Move `path` to the Trash and say where it is there. macOS fails, and
/// deletes nothing, on a volume that has no Trash.
pub fn trash(path: &Path) -> Result<Option<PathBuf>, String> {
    objc2::rc::autoreleasepool(|_| {
        let url = NSURL::from_file_path(path).ok_or("The path is not a file URL")?;
        let mut location = None;
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, Some(&mut location))
            .map_err(|error| error.localizedDescription().to_string())?;
        Ok(location.and_then(|url| url.to_file_path()))
    })
}
