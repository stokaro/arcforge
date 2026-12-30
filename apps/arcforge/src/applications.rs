//! The platform's applications for Open With (#163): Launch Services on
//! macOS, the shell's association handlers on Windows, and the freedesktop
//! databases with the OpenURI portal's chooser on Linux. Also the file
//! manager and the system's name for the Help menu (#148).

#[cfg(any(target_os = "macos", target_os = "linux"))]
use arcforge_platform_fs::archive_folders::MountRestriction;
use arcforge_ui_egui::ArchiveWorkspace;

pub(crate) fn install(workspace: &mut ArchiveWorkspace) {
    #[cfg(any(
        target_os = "macos",
        windows,
        target_os = "linux",
        target_os = "freebsd"
    ))]
    workspace.set_applications(std::sync::Arc::new(Platform::new()));
    #[cfg(not(any(
        target_os = "macos",
        windows,
        target_os = "linux",
        target_os = "freebsd"
    )))]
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
    fn list(
        &self,
        name: &str,
        _icon_pixels: Option<u16>,
    ) -> Result<Vec<arcforge_ui_egui::Application>, String> {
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
        listed_for: &str,
        application: &arcforge_ui_egui::Application,
    ) -> Result<(), String> {
        let _ = listed_for;
        arcforge_platform_macos::open_with(path, std::path::Path::new(&application.id))
    }

    /// The workspace shows an Open panel of applications, as Finder's
    /// Other… does.
    fn chooser(
        &self,
        _parent: arcforge_ui_egui::AlertParent,
    ) -> Option<arcforge_ui_egui::ChooserFuture> {
        None
    }

    fn has_chooser(&self) -> bool {
        false
    }

    fn is_arcforge(&self, application: &arcforge_ui_egui::Application) -> bool {
        // Another copy of ArcForge is ArcForge too.
        let path = std::path::Path::new(&application.id);
        path.file_name().is_some_and(|name| name == "ArcForge.app")
            || arcforge_platform_macos::own_bundle().is_some_and(|own| own == path)
    }

    fn default_change(&self) -> arcforge_ui_egui::DefaultChange {
        match arcforge_platform_macos::own_bundle() {
            Some(_) => arcforge_ui_egui::DefaultChange::Direct,
            None => arcforge_ui_egui::DefaultChange::Unavailable,
        }
    }

    fn make_default(&self, names: &[String]) -> Result<(), String> {
        let own = arcforge_platform_macos::own_bundle()
            .ok_or("ArcForge does not run as an installed app")?;
        arcforge_platform_macos::make_default(
            &own,
            names,
            arcforge_core::BuildVariant::CURRENT.is_sandboxed(),
        )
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
    fn list(
        &self,
        name: &str,
        icon_pixels: Option<u16>,
    ) -> Result<Vec<arcforge_ui_egui::Application>, String> {
        Ok(
            arcforge_platform_windows::applications_for(name, icon_pixels)?
                .into_iter()
                .map(|application| arcforge_ui_egui::Application {
                    id: application.id,
                    name: application.name,
                    default: application.default,
                    windows_icon: application.icon,
                })
                .collect(),
        )
    }

    fn open(
        &self,
        path: &std::path::Path,
        listed_for: &str,
        application: &arcforge_ui_egui::Application,
    ) -> Result<(), String> {
        arcforge_platform_windows::open_with(path, listed_for, &application.id)
    }

    fn chooser(
        &self,
        parent: arcforge_ui_egui::AlertParent,
    ) -> Option<arcforge_ui_egui::ChooserFuture> {
        let owner = match parent.window {
            Some(raw_window_handle::RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
            _ => None,
        };
        use arcforge_ui_egui::ChooserOutcome;

        let chooser: arcforge_ui_egui::Chooser = Box::new(move |path, _| {
            arcforge_platform_windows::choose_application(path, owner).map(|opened| {
                if opened {
                    ChooserOutcome::Opened
                } else {
                    ChooserOutcome::Canceled
                }
            })
        });
        Some(Box::pin(std::future::ready(chooser)))
    }

    fn is_arcforge(&self, application: &arcforge_ui_egui::Application) -> bool {
        // The handler's name is the path of its program.
        application
            .id
            .rsplit(['\\', '/'])
            .next()
            .is_some_and(|name| name.eq_ignore_ascii_case("arcforge.exe"))
    }

    fn archive_icon_picker(&self) -> Option<&'static arcforge_ui_egui::ArchiveIconPicker> {
        static PICKER: arcforge_ui_egui::ArchiveIconPicker =
            arcforge_ui_egui::ArchiveIconPicker::new(arcforge_platform_windows::archive_icons);
        Some(&PICKER)
    }

    fn default_change(&self) -> arcforge_ui_egui::DefaultChange {
        arcforge_ui_egui::DefaultChange::SystemSettings("Open Default Apps Settings…")
    }

    fn make_default(&self, _names: &[String]) -> Result<(), String> {
        arcforge_platform_windows::open_default_apps("ArcForge")
    }
}

/// The desktop entry the packages install.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
const DESKTOP_ENTRY: &str = "org.stokaro.arcforge.desktop";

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
    fn list_key(&self, name: &str) -> String {
        // shared-mime-info allows literal names, compound extensions, and
        // case-sensitive patterns. The last suffix alone is not a cache key.
        name.rsplit('/').next().unwrap_or(name).to_owned()
    }

    fn list(
        &self,
        name: &str,
        _icon_pixels: Option<u16>,
    ) -> Result<Vec<arcforge_ui_egui::Application>, String> {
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
        listed_for: &str,
        application: &arcforge_ui_egui::Application,
    ) -> Result<(), String> {
        let _ = listed_for;
        arcforge_platform_linux::open_with(path, std::path::Path::new(&application.id))
    }

    fn is_arcforge(&self, application: &arcforge_ui_egui::Application) -> bool {
        std::path::Path::new(&application.id)
            .file_name()
            .is_some_and(|name| name == DESKTOP_ENTRY)
    }

    fn default_change(&self) -> arcforge_ui_egui::DefaultChange {
        arcforge_ui_egui::DefaultChange::Direct
    }

    fn make_default(&self, names: &[String]) -> Result<(), String> {
        arcforge_platform_linux::make_default(DESKTOP_ENTRY, names, &self.0)
    }

    fn chooser(
        &self,
        parent: arcforge_ui_egui::AlertParent,
    ) -> Option<arcforge_ui_egui::ChooserFuture> {
        use arcforge_platform_linux::ApplicationChoice;
        use arcforge_ui_egui::ChooserOutcome;

        self.has_chooser().then(|| {
            Box::pin(async move {
                let export = match parent.window {
                    Some(window) => {
                        arcforge_platform_linux::export_window_async(
                            &window,
                            parent.display.as_ref(),
                        )
                        .await
                    }
                    None => None,
                };
                let chooser: arcforge_ui_egui::Chooser = Box::new(move |path, cancel| {
                    arcforge_platform_linux::choose_application(path, export.as_ref(), || {
                        cancel.is_cancelled()
                    })
                    .map(|choice| match choice {
                        ApplicationChoice::Opened => ChooserOutcome::Opened,
                        ApplicationChoice::Canceled => ChooserOutcome::Canceled,
                        ApplicationChoice::Unconfirmed(reason) => {
                            ChooserOutcome::Unconfirmed(reason)
                        }
                    })
                });
                chooser
            }) as arcforge_ui_egui::ChooserFuture
        })
    }

    fn has_chooser(&self) -> bool {
        arcforge_platform_linux::has_session_bus()
    }
}

/// The desktop's file manager and the system's name for the Help menu.
pub(crate) fn install_desktop(workspace: &mut ArchiveWorkspace) {
    #[cfg(windows)]
    crate::archive_folders::install(workspace);
    #[cfg(target_os = "macos")]
    if !arcforge_core::BuildVariant::CURRENT.attaches_disk_images()
        || !workspace.edition().variant.attaches_disk_images()
    {
        workspace.set_archive_folder_restriction(MountRestriction::AppStore);
    } else if !arcforge_platform_macos::archive_volumes::supported() {
        workspace.set_archive_folder_restriction(MountRestriction::OldMacOs);
    } else {
        crate::archive_folders::install(workspace);
    }
    #[cfg(target_os = "linux")]
    if let Some(reason) = MountRestriction::current() {
        workspace.set_archive_folder_restriction(reason);
    } else {
        workspace.set_archive_folders(
            |path, expected, check, _| {
                arcforge_platform_linux::archive_folders::open(path, expected, check)
            },
            arcforge_platform_linux::archive_folders::show,
        );
        workspace
            .set_protected_folder_action(arcforge_platform_linux::archive_folders::open_protected);
    }
    #[cfg(any(
        target_os = "macos",
        windows,
        target_os = "linux",
        target_os = "freebsd"
    ))]
    workspace.set_desktop(std::sync::Arc::new(Desktop {
        actions: crate::post_actions::host(),
    }));
    #[cfg(not(any(
        target_os = "macos",
        windows,
        target_os = "linux",
        target_os = "freebsd"
    )))]
    let _ = workspace;
}

#[cfg(any(
    target_os = "macos",
    windows,
    target_os = "linux",
    target_os = "freebsd"
))]
struct Desktop {
    actions: arcforge_ui_egui::SharedPostActionHost,
}

/// Bind the action worker to this archive's top-level window. The user can
/// switch to another archive before the worker shows a notification.
#[cfg(windows)]
pub(crate) fn bind_desktop_window(
    workspace: &mut ArchiveWorkspace,
    owner: arcforge_platform_windows::OwnerWindow,
) {
    workspace.set_desktop(std::sync::Arc::new(Desktop {
        actions: crate::post_actions::window_host(owner),
    }));
}

#[cfg(any(
    target_os = "macos",
    windows,
    target_os = "linux",
    target_os = "freebsd"
))]
impl arcforge_ui_egui::Desktop for Desktop {
    #[cfg(target_os = "macos")]
    fn copy_support_report(&self, text: &str) -> bool {
        arcforge_platform_macos::copy_support_report(text)
    }

    #[cfg(target_os = "macos")]
    fn pasteboard_revision(&self) -> Option<isize> {
        arcforge_platform_macos::pasteboard_revision()
    }

    #[cfg(target_os = "macos")]
    fn copy_hex_if_current(&self, text: &str, revision: isize) -> Option<bool> {
        arcforge_platform_macos::copy_hex_if_current(text, revision)
    }

    #[cfg(target_os = "macos")]
    fn renderer_name(&self) -> &'static str {
        match crate::platform::macos_renderer() {
            eframe::Renderer::Wgpu => "eframe wgpu (Metal)",
            eframe::Renderer::Glow => "eframe glow (OpenGL)",
        }
    }

    #[cfg(target_os = "macos")]
    fn reveal_files(&self, files: &[std::path::PathBuf]) -> Result<(), String> {
        arcforge_platform_macos::reveal_files(files)
    }

    fn reveal(&self, path: &std::path::Path) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        return arcforge_platform_macos::reveal(path);
        #[cfg(windows)]
        return arcforge_platform_windows::reveal(path);
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        return arcforge_platform_linux::reveal(path);
    }

    fn system(&self) -> String {
        #[cfg(target_os = "macos")]
        return arcforge_platform_macos::system_name();
        #[cfg(windows)]
        return arcforge_platform_windows::system_name();
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        return arcforge_platform_linux::system_name();
    }

    fn desktop_setup_probe(&self) -> Option<fn() -> Vec<String>> {
        Some(desktop_setup)
    }

    fn trash(
        &self,
        parent: Option<raw_window_handle::RawWindowHandle>,
    ) -> arcforge_ui_egui::TrashFile {
        #[cfg(target_os = "macos")]
        {
            let _ = parent;
            Box::new(arcforge_platform_macos::trash)
        }
        #[cfg(windows)]
        {
            // Windows asks before deleting a file from a volume without a
            // Recycle Bin; the question belongs to this window.
            let owner = match parent {
                Some(raw_window_handle::RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
                _ => None,
            };
            Box::new(move |path: &std::path::Path| arcforge_platform_windows::recycle(path, owner))
        }
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            let _ = parent;
            Box::new(arcforge_platform_linux::trash)
        }
    }

    fn post_actions(&self) -> Option<arcforge_ui_egui::SharedPostActionHost> {
        Some(self.actions.clone())
    }
}

#[cfg(any(
    target_os = "macos",
    windows,
    target_os = "linux",
    target_os = "freebsd"
))]
fn desktop_setup() -> Vec<String> {
    use arcforge_core::archive::post_action::HostFeature;
    #[cfg(target_os = "macos")]
    let mut report: Vec<String> = arcforge_platform_macos::desktop_setup()
        .into_iter()
        .map(str::to_owned)
        .collect();
    #[cfg(windows)]
    let mut report: Vec<String> = arcforge_platform_windows::desktop_setup()
        .into_iter()
        .map(str::to_owned)
        .collect();
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    let mut report = arcforge_platform_linux::applications::arcforge_setup(
        &arcforge_platform_linux::applications::Environment::current(),
    );
    let host = crate::post_actions::host();
    if host.unavailable(HostFeature::Reveal).is_some() {
        report.push("Reveal requires a desktop session. You can still browse and use the extraction output path.".into());
    }
    let notification = if host.unavailable(HostFeature::Notify).is_none() {
        "Completion notifications are available to request from the desktop."
    } else {
        #[cfg(target_os = "macos")]
        {
            if arcforge_platform_macos::own_bundle().is_some() {
                "Completion notifications are off. Allow ArcForge in System Settings > Notifications."
            } else {
                "Completion notifications require the installed ArcForge.app. Open the application bundle."
            }
        }
        #[cfg(windows)]
        {
            "Completion notifications need the Windows taskbar. Open ArcForge in a desktop session with Explorer running."
        }
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            "The desktop notification service is unavailable. Check that the session and its notification daemon are running."
        }
    };
    report.push(notification.into());
    report
}
