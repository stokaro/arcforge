//! The platform's applications for Open With (#163): Launch Services on
//! macOS, the shell's association handlers on Windows, and the freedesktop
//! databases with the OpenURI portal's chooser on Linux.

use arcforge_ui_egui::ArchiveWorkspace;

pub(crate) fn install(workspace: &mut ArchiveWorkspace) {
    #[cfg(any(target_os = "macos", windows, target_os = "linux", target_os = "freebsd"))]
    workspace.set_applications(std::sync::Arc::new(Platform::new()));
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux", target_os = "freebsd")))]
    let _ = workspace;
}

#[cfg(target_os = "macos")]
struct Platform;

#[cfg(target_os = "macos")]
impl Platform {
    fn new() -> Self {
        Self
    }
}

#[cfg(target_os = "macos")]
impl arcforge_ui_egui::Applications for Platform {
    fn list(&self, name: &str) -> Result<Vec<arcforge_ui_egui::Application>, String> {
        Ok(arcforge_platform_macos::applications_for(name)?
            .into_iter()
            .map(|application| arcforge_ui_egui::Application {
                id: application.path.to_string_lossy().into_owned(),
                name: application.name,
                default: application.default,
            })
            .collect())
    }

    fn open(
        &self,
        path: &std::path::Path,
        application: &arcforge_ui_egui::Application,
    ) -> Result<(), String> {
        arcforge_platform_macos::open_with(path, std::path::Path::new(&application.id))
    }

    /// The workspace shows an Open panel of applications, as Finder's
    /// Other… does.
    fn chooser(
        &self,
        _parent: Option<raw_window_handle::RawWindowHandle>,
    ) -> Option<arcforge_ui_egui::Chooser> {
        None
    }

    fn has_chooser(&self) -> bool {
        false
    }
}

#[cfg(windows)]
struct Platform;

#[cfg(windows)]
impl Platform {
    fn new() -> Self {
        Self
    }
}

#[cfg(windows)]
impl arcforge_ui_egui::Applications for Platform {
    fn list(&self, name: &str) -> Result<Vec<arcforge_ui_egui::Application>, String> {
        Ok(arcforge_platform_windows::applications_for(name)?
            .into_iter()
            .map(|application| arcforge_ui_egui::Application {
                id: application.id,
                name: application.name,
                default: application.default,
            })
            .collect())
    }

    fn open(
        &self,
        path: &std::path::Path,
        application: &arcforge_ui_egui::Application,
    ) -> Result<(), String> {
        arcforge_platform_windows::open_with(path, &application.id)
    }

    fn chooser(
        &self,
        parent: Option<raw_window_handle::RawWindowHandle>,
    ) -> Option<arcforge_ui_egui::Chooser> {
        let owner = match parent {
            Some(raw_window_handle::RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
            _ => None,
        };
        Some(Box::new(move |path: &std::path::Path| {
            arcforge_platform_windows::choose_application(path, owner)
        }))
    }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
struct Platform(arcforge_platform_linux::Environment);

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
impl Platform {
    fn new() -> Self {
        Self(arcforge_platform_linux::Environment::current())
    }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
impl arcforge_ui_egui::Applications for Platform {
    fn list(&self, name: &str) -> Result<Vec<arcforge_ui_egui::Application>, String> {
        Ok(arcforge_platform_linux::applications_for(name, &self.0)?
            .into_iter()
            .map(|application| arcforge_ui_egui::Application {
                id: application.desktop_file.to_string_lossy().into_owned(),
                name: application.name,
                default: application.default,
            })
            .collect())
    }

    fn open(
        &self,
        path: &std::path::Path,
        application: &arcforge_ui_egui::Application,
    ) -> Result<(), String> {
        arcforge_platform_linux::open_with(path, std::path::Path::new(&application.id))
    }

    fn chooser(
        &self,
        parent: Option<raw_window_handle::RawWindowHandle>,
    ) -> Option<arcforge_ui_egui::Chooser> {
        // The portal's identifier for an X11 window; a Wayland surface
        // needs an exported handle (xdg-foreign), which winit has not, so
        // the chooser opens without a parent there.
        let parent = match parent {
            Some(raw_window_handle::RawWindowHandle::Xlib(handle)) => {
                format!("x11:{:x}", handle.window)
            }
            Some(raw_window_handle::RawWindowHandle::Xcb(handle)) => {
                format!("x11:{:x}", handle.window.get())
            }
            _ => String::new(),
        };
        self.has_chooser().then(|| {
            Box::new(move |path: &std::path::Path| {
                arcforge_platform_linux::choose_application(path, &parent)
            }) as arcforge_ui_egui::Chooser
        })
    }

    fn has_chooser(&self) -> bool {
        arcforge_platform_linux::has_session_bus()
    }
}
