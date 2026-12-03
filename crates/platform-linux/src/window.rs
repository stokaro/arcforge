//! The identifier that lets a dialog of another process belong to an
//! ArcForge window (#172): `x11:HEX` for an X11 window, and
//! `wayland:HANDLE` for a Wayland surface exported with
//! xdg-foreign-unstable-v2. These are the forms the XDG portals take for a
//! parent window, and GTK imports the Wayland handle with
//! `gdk_wayland_toplevel_set_transient_for_exported`.

use raw_window_handle::{RawDisplayHandle, RawWindowHandle};

/// A window's identifier. A Wayland handle is valid only while this value
/// lives: dropping it withdraws the export, so keep it until the dialog
/// has closed.
pub struct WindowExport {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    identifier: ashpd::WindowIdentifier,
}

impl WindowExport {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    pub(crate) fn portal_identifier(&self) -> &ashpd::WindowIdentifier {
        &self.identifier
    }

    /// `x11:HEX` or `wayland:HANDLE`.
    pub fn identifier(&self) -> String {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            self.identifier.to_string()
        }
        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
        {
            String::new()
        }
    }
}

/// The identifier of `window`, or None when it has none: a compositor
/// without xdg-foreign, or a platform other than X11 and Wayland. On Wayland
/// this asks the compositor and waits for its answer, a round trip on the
/// window's own connection, so it takes the display handle too.
pub fn export_window(
    window: &RawWindowHandle,
    display: Option<&RawDisplayHandle>,
) -> Option<WindowExport> {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        async_io::block_on(export_window_async(window, display))
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    {
        let _ = (window, display);
        None
    }
}

/// Obtain the parent identifier without waiting on the window's event loop.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub async fn export_window_async(
    window: &RawWindowHandle,
    display: Option<&RawDisplayHandle>,
) -> Option<WindowExport> {
    ashpd::WindowIdentifier::from_raw_handle(window, display)
        .await
        .map(|identifier| WindowExport { identifier })
        // A compositor that sent no handle leaves "wayland:" alone,
        // which names no window.
        .filter(|export| !export.identifier().ends_with(':'))
}

#[cfg(all(test, any(target_os = "linux", target_os = "freebsd")))]
mod tests {
    use std::num::NonZeroU32;

    use raw_window_handle::{XcbWindowHandle, XlibWindowHandle};

    use super::*;

    #[test]
    fn an_x11_window_is_named_by_its_id_in_hexadecimal() {
        let xlib = RawWindowHandle::Xlib(XlibWindowHandle::new(0x1a0_0007));
        assert_eq!(
            export_window(&xlib, None).unwrap().identifier(),
            "x11:1a00007"
        );
        let xcb = RawWindowHandle::Xcb(XcbWindowHandle::new(NonZeroU32::new(0x2c).unwrap()));
        assert_eq!(export_window(&xcb, None).unwrap().identifier(), "x11:2c");
    }

    #[test]
    fn a_wayland_window_without_its_display_has_no_identifier() {
        let surface = std::ptr::NonNull::<std::ffi::c_void>::dangling();
        let wayland =
            RawWindowHandle::Wayland(raw_window_handle::WaylandWindowHandle::new(surface));
        assert!(export_window(&wayland, None).is_none());
    }
}
