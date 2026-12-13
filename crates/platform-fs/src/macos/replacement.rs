//! Where macOS lets a program write the new version of one file, without
//! AppKit.

use std::io;
use std::path::{Path, PathBuf};

use objc2_foundation::{NSFileManager, NSSearchPathDirectory, NSSearchPathDomainMask, NSURL};

/// Make a new folder to write a replacement of the file at `path` in, as
/// documents of AppKit do. It is on the volume of `path` when the volume
/// allows it, so a file renames out of it into place, and the App Sandbox
/// lets a program that may write that one file write there too. The caller
/// removes it.
pub fn replacement_folder(path: &Path) -> io::Result<PathBuf> {
    objc2::rc::autoreleasepool(|_| {
        let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "not a path of a file");
        let url = NSURL::from_file_path(path).ok_or_else(invalid)?;
        NSFileManager::defaultManager()
            .URLForDirectory_inDomain_appropriateForURL_create_error(
                NSSearchPathDirectory::ItemReplacementDirectory,
                NSSearchPathDomainMask::UserDomainMask,
                Some(&url),
                true,
            )
            .map_err(|error| io::Error::other(error.localizedDescription().to_string()))?
            .to_file_path()
            .ok_or_else(invalid)
    })
}
