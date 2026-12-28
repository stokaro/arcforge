//! Freedesktop integration for Linux desktops, independent of the archive
//! model and the renderer.
//!
//! winit reports no system appearance on X11 or Wayland. GTK 4, libadwaita
//! and Qt read it from the XDG Settings portal, and so does ArcForge.
//!
//! A notification goes to the desktop's own service over D-Bus.
//!
//! Open With reads the applications for a type from the freedesktop
//! databases, starts one through `gio launch`, and shows the desktop's own
//! chooser through the OpenURI portal.
//!
//! A dialog shown by another process (the GTK alert helper) is made
//! transient for the ArcForge window through the window's identifier: its
//! X11 window ID, or a handle exported with xdg-foreign on Wayland.

pub mod applications;
#[cfg(target_os = "linux")]
pub mod archive_folders;
#[cfg(target_os = "linux")]
pub mod desktop_open;
#[cfg(target_os = "linux")]
mod file_chooser;
#[cfg(target_os = "linux")]
mod file_icons;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod notification;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod portal;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod reconnect;
#[cfg(all(test, any(target_os = "linux", target_os = "freebsd")))]
mod small_bus;
// The file is the platform-fs crate's, which goes to crates.io and may
// package only its own files; the desktop takes the same code from it.
#[path = "../../platform-fs/src/linux/trash.rs"]
mod trash;
#[cfg(target_os = "linux")]
pub mod wayland_drag;
mod window;
#[cfg(target_os = "linux")]
pub mod x11_drag;

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub use notification::{notifications_unavailable, notify};
pub use trash::{trash, trash_unavailable};
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub use window::export_window_async;
pub use window::{WindowExport, export_window};
#[cfg(target_os = "linux")]
pub use window::{
    X11Space, focus_x11_from_startup_id, keep_x11_window_over, wake_x11_ime, x11_space,
};

pub use applications::{Application, Environment, applications_for, make_default};
#[cfg(target_os = "linux")]
pub use file_chooser::{ChooserFormats, ChooserMode, ChooserRequest, Chosen, choose_files};
#[cfg(target_os = "linux")]
pub use file_icons::{FileTypeIcon, file_type_icon};

/// Open `file` with the application its desktop file describes, as GIO
/// launches it: field codes, D-Bus activation and terminal applications
/// included. Needs `gio launch` from GLib 2.72 or later.
pub fn open_with(file: &std::path::Path, desktop_file: &std::path::Path) -> Result<(), String> {
    let mut command = std::process::Command::new("gio");
    command.arg("launch").arg(desktop_file).arg(file);
    wait_for_launch(command)
}

fn wait_for_launch(mut command: std::process::Command) -> Result<(), String> {
    use std::process::Stdio;

    // The editor can inherit GIO's streams and keep them open for its whole
    // session. Give it a working sink and wait only for the launch command.
    let status = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("gio: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "gio launch returned {status}. Check that the selected application is installed and that GIO supports launch (GLib 2.72 or later)."
        ))
    }
}

#[cfg(all(test, unix))]
mod launch_tests {
    use super::*;
    use std::process::Command;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    #[test]
    fn a_successful_launch_returns_before_the_editor_releases_stderr() {
        let directory = tempfile::tempdir().unwrap();
        let stop = directory.path().join("stop");
        let closed = directory.path().join("closed");
        let mut launcher = Command::new("/bin/sh");
        launcher
            .arg("-c")
            .arg(
                "(remaining=500; while [ ! -e \"$1\" ] && [ \"$remaining\" -gt 0 ]; do
                    remaining=$((remaining - 1)); sleep 0.02
                done; echo closed >&2 && : > \"$2\") & exit 0",
            )
            .arg("launcher")
            .arg(&stop)
            .arg(&closed);
        let (sender, receiver) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let _ = sender.send(wait_for_launch(launcher));
        });
        let result = receiver.recv_timeout(Duration::from_secs(5));
        std::fs::write(&stop, []).unwrap();
        thread.join().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !closed.exists() {
            assert!(
                Instant::now() < deadline,
                "the synthetic editor did not exit"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(result.expect("the launcher waited for the editor"), Ok(()));
    }

    #[test]
    fn a_failed_launch_reports_its_exit_status() {
        let mut launcher = Command::new("/bin/sh");
        launcher.arg("-c").arg("echo rejected >&2; exit 13");
        let error = wait_for_launch(launcher).expect_err("the editor was not started");
        assert!(
            error.starts_with("gio launch returned exit status: 13."),
            "{error}"
        );
    }
}

/// Show `path` selected in the desktop's file manager through the
/// `org.freedesktop.FileManager1` D-Bus interface that GNOME Files, Dolphin,
/// Nemo, Caja and Thunar provide, or open its folder with `gio open` when
/// none answers. Blocks until the request is sent, so call it off the event
/// loop.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn reveal(path: &std::path::Path) -> Result<(), String> {
    let uri = file_uri(path)?;
    if has_session_bus() && async_io::block_on(portal::show("ShowItems", &uri)).is_ok() {
        return Ok(());
    }
    gio_open_folder(path.parent().ok_or("The file has no folder")?)
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn gio_open_folder(folder: &std::path::Path) -> Result<(), String> {
    let status = gio_open_command(folder)
        .status()
        .map_err(|error| format!("gio: {error}"))?;
    gio_result(status)
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn gio_open_command(folder: &std::path::Path) -> std::process::Command {
    let mut command = std::process::Command::new("gio");
    command
        .arg("open")
        .arg(folder)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    command
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn gio_result(status: std::process::ExitStatus) -> Result<(), String> {
    if status.success() {
        Ok(())
    } else {
        Err(format!("gio open returned {status}"))
    }
}

/// The `file://` URI of an absolute path, its bytes percent-encoded as
/// RFC 8089 asks, so a name in any encoding survives.
#[cfg(unix)]
pub fn file_uri(path: &std::path::Path) -> Result<String, String> {
    use std::os::unix::ffi::OsStrExt;
    if !path.is_absolute() {
        return Err("The path is not absolute".into());
    }
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~!$&'()*+,;=:@".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    Ok(uri)
}

/// The distribution and desktop, such as "Ubuntu 24.04.1 LTS, GNOME on
/// wayland", from `os-release` and the session's variables.
pub fn system_name() -> String {
    use std::io::Read;
    let mut text = String::new();
    let release = ["/etc/os-release", "/usr/lib/os-release"]
        .into_iter()
        .find_map(|path| {
            text.clear();
            std::fs::File::open(path)
                .and_then(|file| file.take(64 * 1024).read_to_string(&mut text))
                .ok()?;
            text.lines().find_map(|line| {
                let value = line.strip_prefix("PRETTY_NAME=")?;
                Some(value.trim().trim_matches('"').to_owned())
            })
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Linux".to_owned());
    let variable = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    match (
        variable("XDG_CURRENT_DESKTOP"),
        variable("XDG_SESSION_TYPE"),
    ) {
        (Some(desktop), Some(session)) => format!("{release}, {desktop} on {session}"),
        (Some(desktop), None) => format!("{release}, {desktop}"),
        (None, Some(session)) => format!("{release}, {session}"),
        (None, None) => release,
    }
}

/// Whether a session bus is there for the desktop portal's chooser.
pub fn has_session_bus() -> bool {
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|address| !address.is_empty())
        || std::env::var_os("XDG_RUNTIME_DIR")
            .is_some_and(|folder| std::path::Path::new(&folder).join("bus").exists())
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub enum ApplicationChoice {
    Opened,
    Canceled,
    Unconfirmed(String),
}

/// Show the desktop's application chooser for a private temporary file.
/// The parent export must outlive the request. Call this off the event loop.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn choose_application(
    file: &std::path::Path,
    parent: Option<&WindowExport>,
    canceled: impl Fn() -> bool,
) -> Result<ApplicationChoice, String> {
    let file = std::fs::File::open(file).map_err(|error| error.to_string())?;
    let parent = parent.map(WindowExport::identifier);
    async_io::block_on(portal::open_file(
        &file,
        parent.as_deref().unwrap_or(""),
        canceled,
    ))
    .map_err(|error| match error {
        zbus::Error::FDO(error) if matches!(*error, zbus::fdo::Error::ServiceUnknown(_)) => {
            "No desktop application chooser".into()
        }
        error => error.to_string(),
    })
}

/// The appearance the desktop asks applications to use.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColorScheme {
    /// No preference; GNOME and KDE then use their light style.
    Default,
    PreferDark,
    PreferLight,
}

impl ColorScheme {
    /// The portal's `org.freedesktop.appearance` `color-scheme` value.
    /// Values from a later portal version mean no preference.
    pub fn from_portal(value: u32) -> Self {
        match value {
            1 => Self::PreferDark,
            2 => Self::PreferLight,
            _ => Self::Default,
        }
    }

    pub fn is_dark(self) -> bool {
        self == Self::PreferDark
    }
}

/// An initial value or update published by the desktop Settings portal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppearanceChange {
    ColorScheme(ColorScheme),
    ReduceMotion(bool),
}

/// Read and watch desktop appearance on a worker thread. Without a session
/// bus or the Settings portal, the caller keeps its defaults.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn watch_appearance(
    changed: impl Fn(AppearanceChange) + Send + 'static,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("arcforge-appearance".into())
        .spawn(move || {
            let session = zbus::connection::Builder::session;
            if let Err(error) = async_io::block_on(portal::watch(session, changed)) {
                eprintln!("arcforge: the desktop appearance settings are unavailable: {error}");
            }
        })
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::ColorScheme;

    #[cfg(unix)]
    #[test]
    fn file_uris_encode_every_byte_outside_the_safe_set() {
        use std::os::unix::ffi::OsStrExt;
        let path = std::path::Path::new(std::ffi::OsStr::from_bytes(
            b"/tmp/R\xe9sum\xc3\xa9 #1?.zip",
        ));
        assert_eq!(
            super::file_uri(path).unwrap(),
            "file:///tmp/R%E9sum%C3%A9%20%231%3F.zip"
        );
        assert!(super::file_uri(std::path::Path::new("relative")).is_err());
    }

    #[test]
    fn portal_values_map_to_schemes() {
        assert_eq!(ColorScheme::from_portal(0), ColorScheme::Default);
        assert_eq!(ColorScheme::from_portal(1), ColorScheme::PreferDark);
        assert_eq!(ColorScheme::from_portal(2), ColorScheme::PreferLight);
        assert_eq!(ColorScheme::from_portal(7), ColorScheme::Default);
        assert!(ColorScheme::PreferDark.is_dark());
        assert!(!ColorScheme::Default.is_dark());
    }
}
