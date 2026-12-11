//! Freedesktop integration for Linux desktops, independent of the archive
//! model and the renderer.
//!
//! winit reports no system appearance on X11 or Wayland. GTK 4, libadwaita
//! and Qt read it from the XDG Settings portal, and so does ArcForge.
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
mod file_chooser;
#[cfg(target_os = "linux")]
mod file_icons;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod portal;
mod window;

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub use window::export_window_async;
#[cfg(target_os = "linux")]
pub use window::wake_x11_ime;
pub use window::{WindowExport, export_window};

pub use applications::{Application, Environment, applications_for, make_default};
#[cfg(target_os = "linux")]
pub use file_chooser::{ChooserFormats, ChooserMode, ChooserRequest, Chosen, choose_files};
#[cfg(target_os = "linux")]
pub use file_icons::{FileTypeIcon, file_type_icon};

/// Open `file` with the application its desktop file describes, as GIO
/// launches it: field codes, D-Bus activation and terminal applications
/// included. Needs `gio launch` from GLib 2.72 or later.
pub fn open_with(file: &std::path::Path, desktop_file: &std::path::Path) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let output = Command::new("gio")
        .arg("launch")
        .arg(desktop_file)
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("gio: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr);
    let message = message.lines().next().unwrap_or_default().trim();
    if message.contains("Unknown command") {
        Err("gio launch needs GLib 2.72 or later".into())
    } else if message.is_empty() {
        Err(format!("gio launch returned {}", output.status))
    } else {
        Err(message.to_owned())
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
    if has_session_bus() && async_io::block_on(portal::show_items(&uri)).is_ok() {
        return Ok(());
    }
    let folder = path.parent().ok_or("The file has no folder")?;
    let status = std::process::Command::new("gio")
        .arg("open")
        .arg(folder)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|error| format!("gio: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("gio open returned {status}"))
    }
}

/// Move `path` to the desktop's Trash with `gio trash`, which follows the
/// freedesktop Trash specification. A volume without a Trash folder makes it
/// fail rather than delete the file.
pub fn trash(path: &std::path::Path) -> Result<(), String> {
    let output = std::process::Command::new("gio")
        .arg("trash")
        .arg("--")
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|error| format!("gio: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr);
    match message.lines().next().map(str::trim) {
        Some(line) if !line.is_empty() => Err(line.to_owned()),
        _ => Err(format!("gio trash returned {}", output.status)),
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
        zbus::Error::MethodError(name, _, _)
            if name.as_str() == "org.freedesktop.DBus.Error.ServiceUnknown" =>
        {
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
            if let Err(error) = async_io::block_on(portal::watch(changed)) {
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
