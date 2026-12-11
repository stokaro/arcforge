//! Security-scoped bookmarks: access to a folder the user chose, kept for
//! later runs of an edition in the App Sandbox (#634). See ../../README.md.

use std::io;
use std::path::{Path, PathBuf};

use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_foundation::{
    NSData, NSError, NSURL, NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions,
};

/// Access that a bookmark started. It ends when this is dropped.
pub struct ScopedAccess {
    url: Retained<NSURL>,
    path: PathBuf,
    stale: bool,
}

impl ScopedAccess {
    /// Where the file or folder is now.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The bookmark still works and has to be made again.
    pub fn is_stale(&self) -> bool {
        self.stale
    }
}

impl Drop for ScopedAccess {
    fn drop(&mut self) {
        // SAFETY: `start_bookmark` started access for this URL once, and it
        // is stopped once.
        unsafe { self.url.stopAccessingSecurityScopedResource() };
    }
}

/// A security-scoped bookmark of `path`, which this process may use now.
/// Blocks on the file system.
pub fn create_bookmark(path: &Path) -> io::Result<Vec<u8>> {
    let url = NSURL::from_file_path(path).ok_or_else(|| io::Error::other("the path is empty"))?;
    url.bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
        NSURLBookmarkCreationOptions::WithSecurityScope,
        None,
        None,
    )
    .map(|data| data.to_vec())
    .map_err(system_error)
}

/// Resolve `bookmark` and start access to what it names, without mounting a
/// volume and without asking the user anything. Blocks on the file system.
pub fn start_bookmark(bookmark: &[u8]) -> io::Result<ScopedAccess> {
    let mut stale = Bool::NO;
    // SAFETY: `stale` is valid for the write for the whole call.
    let url = unsafe {
        NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
            &NSData::with_bytes(bookmark),
            NSURLBookmarkResolutionOptions::WithSecurityScope
                | NSURLBookmarkResolutionOptions::WithoutUI
                | NSURLBookmarkResolutionOptions::WithoutMounting,
            None,
            &mut stale,
        )
    }
    .map_err(system_error)?;
    let path = url
        .to_file_path()
        .ok_or_else(|| io::Error::other("the bookmark names no file"))?;
    // Foundation spells the name with its accents apart.
    let path = path.canonicalize().unwrap_or(path);
    // SAFETY: `ScopedAccess` stops this access once, when it is dropped.
    if !unsafe { url.startAccessingSecurityScopedResource() } {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "macOS no longer allows this folder",
        ));
    }
    Ok(ScopedAccess {
        url,
        path,
        stale: stale.as_bool(),
    })
}

fn system_error(error: Retained<NSError>) -> io::Error {
    io::Error::other(error.localizedDescription().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Outside the App Sandbox macOS gives every process the access, so this
    /// shows only that a bookmark finds its folder again.
    /// docs/mac-app-store-capabilities.md has the runs of the application.
    #[test]
    fn a_bookmark_follows_its_folder_and_a_deleted_one_is_refused() {
        let place = tempfile::tempdir().unwrap();
        let place = place.path().canonicalize().unwrap();
        let (folder, moved) = (place.join("Überprüfung"), place.join("moved"));
        std::fs::create_dir(&folder).unwrap();
        let bookmark = create_bookmark(&folder).unwrap();
        let access = start_bookmark(&bookmark).unwrap();
        assert_eq!(access.path(), folder);
        assert!(!access.is_stale());
        drop(access);
        std::fs::rename(&folder, &moved).unwrap();
        assert_eq!(start_bookmark(&bookmark).unwrap().path(), moved);
        std::fs::remove_dir(&moved).unwrap();
        assert!(start_bookmark(&bookmark).is_err());
        assert!(create_bookmark(&moved).is_err());
        assert!(start_bookmark(b"not a bookmark").is_err());
    }
}
