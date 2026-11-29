//! Freedesktop integration for Linux desktops, independent of the archive
//! model and the renderer.
//!
//! winit reports no system appearance on X11 or Wayland. GTK 4, libadwaita
//! and Qt read it from the XDG Settings portal, and so does ArcForge.
//!
//! Open With reads the applications for a type from the freedesktop
//! databases, starts one through `gio launch`, and shows the desktop's own
//! chooser through the OpenURI portal.

pub mod applications;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod portal;

pub use applications::{Application, Environment, applications_for};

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

/// Whether a session bus is there for the desktop portal's chooser.
pub fn has_session_bus() -> bool {
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|address| !address.is_empty())
        || std::env::var_os("XDG_RUNTIME_DIR")
            .is_some_and(|folder| std::path::Path::new(&folder).join("bus").exists())
}

/// Show the desktop's application chooser for `file` through the OpenURI
/// portal (`OpenFile` with `ask`), which opens the file with the
/// application picked there. `parent` is the portal's window identifier,
/// such as `x11:1e00007`, or empty. Blocks until the portal takes the
/// request, so call it off the event loop.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn choose_application(file: &std::path::Path, parent: &str) -> Result<(), String> {
    let file = std::fs::File::open(file).map_err(|error| error.to_string())?;
    async_io::block_on(portal::open_file(&file, parent)).map_err(|error| match error {
        zbus::Error::MethodError(name, _, _)
            if name.as_str() == "org.freedesktop.DBus.Error.ServiceUnknown" =>
        {
            "No desktop portal".to_owned()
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

/// Follow the desktop's color scheme on a thread of its own: `changed`
/// runs with the current scheme once it is read and again after each
/// change. Without a session bus or the Settings portal it never runs.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn watch_color_scheme(changed: impl Fn(ColorScheme) + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("arcforge-color-scheme".into())
        .spawn(move || {
            if let Err(error) = async_io::block_on(portal::watch(changed)) {
                eprintln!("arcforge: the desktop color scheme is unavailable: {error}");
            }
        })
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::ColorScheme;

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
