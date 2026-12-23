//! Identity and public results for the desktop's read-only archive folders.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{check_private_directory, label_path, mount_directory, mounted_archives};

use std::path::PathBuf;

/// Only a password rejection before mounting may lead to another prompt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MountOutcome {
    Opened { omitted: u64 },
    WrongPassword,
}

/// A distribution without a way to create a folder visible to the host.
/// A future host service can supply its own actions independently of the
/// local helper. Environment hints are never a grant of mount access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MountRestriction {
    Flatpak,
    Snap,
    /// The sandbox of the Mac App Store.
    AppStore,
    /// macOS 11 and 12 attach no disk image from a server.
    OldMacOs,
}

impl MountRestriction {
    #[cfg(target_os = "linux")]
    /// Check the running environment, even when the binary was built outside
    /// the package. The mount namespace is fixed for this process.
    pub fn current() -> Option<Self> {
        static RESTRICTION: std::sync::OnceLock<Option<MountRestriction>> =
            std::sync::OnceLock::new();
        *RESTRICTION.get_or_init(|| {
            Self::detect(std::path::Path::new("/.flatpak-info").is_file(), |name| {
                std::env::var_os(name).is_some_and(|value| !value.is_empty())
            })
        })
    }

    #[cfg(target_os = "linux")]
    fn detect(flatpak_info: bool, present: impl Fn(&str) -> bool) -> Option<Self> {
        if flatpak_info || present("FLATPAK_ID") {
            Some(Self::Flatpak)
        } else if present("SNAP") && present("SNAP_NAME") {
            Some(Self::Snap)
        } else {
            None
        }
    }

    pub fn explanation(self) -> &'static str {
        match self {
            Self::Flatpak => {
                "Open as Folder is unavailable in Flatpak because it has no host helper. To mount archives, use the AppImage, DEB, or RPM. You can still browse, edit, and extract archives in Flatpak."
            }
            Self::Snap => "Open as Folder is unavailable in Snap. You can still extract files.",
            Self::OldMacOs => {
                "Opening an archive as a folder in Finder needs macOS 13 or later. You can still browse and extract it here."
            }
            Self::AppStore => {
                "This edition cannot open an archive as a folder in Finder. You can still browse and extract it here."
            }
        }
    }
}

/// The mount or session ID and its directory. A menu selection can be
/// stale. Revalidate both against the provider before acting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountKey {
    pub id: u64,
    pub path: PathBuf,
}

/// A program has waited long for this file, because its data comes late in
/// the archive. Finder shows nothing meanwhile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LongRead {
    /// The entry's ID in the archive.
    pub entry: u64,
    pub name: String,
    pub decoded: u64,
    /// Zero until it is known.
    pub total: u64,
}

/// The version of an archive that a folder shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderOrigin {
    pub path: PathBuf,
    /// The metadata revision.
    pub revision: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountedArchive {
    pub key: MountKey,
    /// The archive's filename, or the mount point's name for an older helper.
    pub label: String,
    /// Known for a folder that this program has opened itself.
    pub origin: Option<FolderOrigin>,
    /// Only macOS needs it. File Explorer shows its own progress.
    pub read: Option<LongRead>,
}
