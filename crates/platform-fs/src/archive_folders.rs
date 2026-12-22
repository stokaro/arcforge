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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountedArchive {
    pub key: MountKey,
    /// The archive's filename, or the mount point's name for an older helper.
    pub label: String,
}
