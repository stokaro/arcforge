//! Freedesktop integration for Linux desktops, independent of the archive
//! model and the renderer.
//!
//! winit reports no system appearance on X11 or Wayland. GTK 4, libadwaita
//! and Qt read it from the XDG Settings portal, and so does ArcForge.

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod portal;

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
