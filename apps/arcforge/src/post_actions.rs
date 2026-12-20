//! What the desktop does for the actions after an archive operation (#64):
//! the Trash, the file manager and a notification, each the system's own.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use arcforge_core::archive::CancellationToken;
use arcforge_core::archive::post_action::{HostFeature, Notice, PostActionHost, Trashed};

pub(crate) fn host() -> arcforge_ui_egui::SharedPostActionHost {
    Arc::new(Host::default())
}

#[cfg(windows)]
pub(crate) fn window_host(
    owner: arcforge_platform_windows::OwnerWindow,
) -> arcforge_ui_egui::SharedPostActionHost {
    Arc::new(Host { owner: Some(owner) })
}

#[derive(Default)]
struct Host {
    #[cfg(windows)]
    owner: Option<arcforge_platform_windows::OwnerWindow>,
}

impl PostActionHost for Host {
    fn unavailable(&self, feature: HostFeature) -> Option<String> {
        match feature {
            HostFeature::Trash => arcforge_platform_fs::trash_unavailable(),
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            HostFeature::Reveal => (!arcforge_platform_linux::has_session_bus())
                .then(|| "there is no desktop session here".into()),
            #[cfg(any(target_os = "macos", windows))]
            HostFeature::Reveal => None,
            #[cfg(target_os = "macos")]
            HostFeature::Notify => arcforge_platform_macos::notifications_unavailable(),
            #[cfg(windows)]
            HostFeature::Notify => arcforge_platform_windows::notifications_unavailable(),
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            HostFeature::Notify => arcforge_platform_linux::notifications_unavailable(),
        }
    }

    /// The first volume of a set stands for all of them.
    fn reveal(&self, paths: &[PathBuf]) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        return arcforge_platform_macos::reveal(&paths[0]);
        #[cfg(windows)]
        return arcforge_platform_windows::reveal(&paths[0]);
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        return arcforge_platform_linux::reveal(&paths[0]);
    }

    fn notify(&self, notice: &Notice, cancel: &CancellationToken) -> Result<(), String> {
        // Only macOS asks the user first.
        #[cfg(target_os = "macos")]
        return arcforge_platform_macos::notify(&notice.title, &notice.body, &|| {
            cancel.is_cancelled()
        });
        #[cfg(not(target_os = "macos"))]
        let _ = cancel;
        #[cfg(windows)]
        return arcforge_platform_windows::notify_for_window(
            &notice.title,
            &notice.body,
            self.owner,
        );
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        return arcforge_platform_linux::notify(&notice.title, &notice.body);
    }

    /// Not the Trash of the Move menu: on Windows that one can ask and then
    /// delete for good.
    fn trash(&self, path: &Path) -> Result<Trashed, String> {
        arcforge_platform_fs::move_to_trash(path).map(|location| Trashed { location })
    }
}
