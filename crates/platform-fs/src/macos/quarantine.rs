//! The mark of a downloaded file, without AppKit.

use std::io;
use std::path::Path;

use objc2_foundation::{NSDictionary, NSString, NSURL, NSURLQuarantinePropertiesKey};

/// Mark the file or folder at `path` as downloaded, as a browser does. The
/// App Sandbox refuses to write the `com.apple.quarantine` attribute and
/// allows this. macOS writes the attribute's other fields, such as the name
/// of the application.
pub fn mark_downloaded(path: &Path) -> io::Result<()> {
    objc2::rc::autoreleasepool(|_| {
        let url = NSURL::from_file_path(path)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a path of a file"))?;
        // kLSQuarantineTypeKey and kLSQuarantineTypeOtherDownload of
        // LaunchServices/LSQuarantine.h.
        let properties = NSDictionary::from_slices(
            &[&*NSString::from_str("LSQuarantineType")],
            &[&*NSString::from_str("LSQuarantineTypeOtherDownload")],
        );
        // SAFETY: The key names a dictionary with string keys, as here.
        unsafe {
            url.setResourceValue_forKey_error(Some(&properties), NSURLQuarantinePropertiesKey)
        }
        .map_err(|error| io::Error::other(error.localizedDescription().to_string()))
    })
}
