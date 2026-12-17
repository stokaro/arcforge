//! ArcForge's Share extension (#645): Share → ArcForge, in Finder and in
//! other apps, puts the shared files into a new archive.
//!
//! The extension only receives the files. It hands them to ArcForge's
//! "Compress with ArcForge" service, which opens ArcForge, if it is not
//! running, and starts New Archive with them: the user chooses the name,
//! format and folder in ArcForge's review, and ArcForge writes the archive
//! with progress and Stop. The shared files are only read. See README.md.

use std::collections::HashSet;
use std::path::PathBuf;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos;

#[cfg(target_os = "macos")]
pub use macos::run;

/// The service the extension calls: the title of ArcForge's `NSServices`
/// entry for New Archive, as `xtask/src/package.rs` writes it.
pub const SERVICE: &str = "Compress with ArcForge";

/// The bundle identifier of ArcForge.app, which the extension starts.
pub const APPLICATION_ID: &str = "com.stokaro.arcforge";

/// The most items one share passes on, as for a Finder service.
pub const MAX_ITEMS: usize = 10_000;

/// Why a share passes nothing on.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Nothing shared was a file or folder on this Mac.
    NoFiles,
    TooMany,
}

impl Refused {
    /// The text macOS shows when the extension cancels the share.
    pub fn message(&self) -> String {
        match self {
            Self::NoFiles => "ArcForge can put only files and folders into an archive.".into(),
            Self::TooMany => format!(
                "ArcForge can put at most {MAX_ITEMS} items into an archive at once from the Share menu."
            ),
        }
    }
}

/// The files a share passes on: the local paths among what was shared,
/// each once, in the order shared. A shared web link or text has no path.
pub fn shared_paths(
    shared: impl IntoIterator<Item = Option<PathBuf>>,
) -> Result<Vec<PathBuf>, Refused> {
    let mut seen = HashSet::new();
    let mut paths = Vec::new();
    for path in shared.into_iter().flatten() {
        if !path.is_absolute() || !seen.insert(path.clone()) {
            continue;
        }
        if paths.len() == MAX_ITEMS {
            return Err(Refused::TooMany);
        }
        paths.push(path);
    }
    if paths.is_empty() {
        Err(Refused::NoFiles)
    } else {
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An absolute path on the system that runs the tests; `/f` is not one
    /// on Windows, where the shared logic is tested too.
    fn absolute(relative: &str) -> PathBuf {
        std::env::temp_dir().join(relative)
    }

    #[test]
    fn a_share_passes_each_local_file_once_in_order() {
        let paths = shared_paths([
            Some(absolute("a/report.pdf")),
            None,
            Some(absolute("a/Photos")),
            Some(absolute("a/report.pdf")),
            Some(PathBuf::from("relative.txt")),
        ]);
        assert_eq!(
            paths,
            Ok(vec![absolute("a/report.pdf"), absolute("a/Photos")])
        );
    }

    #[test]
    fn a_share_without_files_or_with_too_many_passes_nothing() {
        assert_eq!(shared_paths([None, None]), Err(Refused::NoFiles));
        let many = (0..=MAX_ITEMS).map(|index| Some(absolute(&format!("f/{index}"))));
        assert_eq!(shared_paths(many), Err(Refused::TooMany));
        let exactly = (0..MAX_ITEMS).map(|index| Some(absolute(&format!("f/{index}"))));
        assert_eq!(
            shared_paths(exactly).map(|paths| paths.len()),
            Ok(MAX_ITEMS)
        );
    }
}
