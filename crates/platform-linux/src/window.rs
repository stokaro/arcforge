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
    fn from_identifier(identifier: ashpd::WindowIdentifier) -> Option<Self> {
        // Wayland handles are opaque and can end in a colon. Only the
        // exact empty handle leaves "wayland:" with no window to name.
        (identifier.to_string() != "wayland:").then_some(Self { identifier })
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
        .and_then(WindowExport::from_identifier)
}

#[cfg(target_os = "linux")]
fn x11_startup_time(startup_id: &str) -> Option<u32> {
    let (_, time) = startup_id.rsplit_once("_TIME")?;
    if time.is_empty() || !time.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    time.parse().ok().filter(|time| *time != 0)
}

/// Ask the X11 window manager to honor a launcher's user event on an open document.
/// Completing startup notification alone doesn't request activation of a mapped window.
#[cfg(target_os = "linux")]
pub fn focus_x11_from_startup_id(window: RawWindowHandle, startup_id: &str) {
    use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask};

    let window = match window {
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok(),
        RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
        _ => None,
    };
    let (Some(window), Some(time)) = (window, x11_startup_time(startup_id)) else {
        return;
    };

    fn request(window: u32, time: u32) -> Result<(), Box<dyn std::error::Error>> {
        let (connection, _) = x11rb::connect(None)?;
        let root = connection.get_geometry(window)?.reply()?.root;
        let atom = connection
            .intern_atom(false, b"_NET_ACTIVE_WINDOW")?
            .reply()?
            .atom;
        let event = ClientMessageEvent::new(32, window, atom, [1, time, 0, 0, 0]);
        connection
            .send_event(
                false,
                root,
                EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT,
                event,
            )?
            .check()?;
        Ok(())
    }

    if let Err(error) = std::thread::Builder::new()
        .name("arcforge-x11-activation".into())
        .spawn(move || {
            if let Err(error) = request(window, time) {
                eprintln!("arcforge: could not request X11 document activation: {error}");
            }
        })
    {
        eprintln!("arcforge: could not start the X11 activation request: {error}");
    }
}

/// Deliver an X event to this application window to wake its pending XIM
/// requests, without generating pointer or keyboard input.
#[cfg(target_os = "linux")]
pub fn wake_x11_ime(window: u32) {
    use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask};

    fn notify(window: u32) -> Result<(), Box<dyn std::error::Error>> {
        let (connection, _) = x11rb::connect(None)?;
        let atom = connection
            .intern_atom(false, b"_ARCFORGE_XIM_WAKE")?
            .reply()?
            .atom;
        let event = ClientMessageEvent::new(32, window, atom, [0_u32; 5]);
        connection
            .send_event(false, window, EventMask::NO_EVENT, event)?
            .check()?;
        Ok(())
    }

    if let Err(error) = std::thread::Builder::new()
        .name("arcforge-x11-ime".into())
        .spawn(move || {
            if let Err(error) = notify(window) {
                eprintln!("arcforge: could not wake the X11 input method: {error}");
            }
        })
    {
        eprintln!("arcforge: could not start the X11 input method wake: {error}");
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "freebsd")))]
mod tests {
    use std::num::NonZeroU32;

    use raw_window_handle::{XcbWindowHandle, XlibWindowHandle};

    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn x11_activation_uses_only_a_valid_user_timestamp_from_the_launcher() {
        assert_eq!(x11_startup_time("dolphin/arcforge/12_TIME4819"), Some(4819));
        assert_eq!(
            x11_startup_time("launcher_TIMEone_TIME4294967295"),
            Some(u32::MAX)
        );
        for id in [
            "",
            "0",
            "opaque-token",
            "kio_TIME0",
            "kio_TIME+34",
            "kio_TIME4294967296",
            "kio_TIME12_more",
        ] {
            assert_eq!(x11_startup_time(id), None, "{id}");
        }
    }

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
    fn keeps_an_exported_wayland_handle_ending_in_a_colon() {
        let opaque_handle = ashpd::WindowIdentifier::from_xdg_foreign_exported("example:".into());
        let export = WindowExport::from_identifier(opaque_handle).expect("a nonempty handle");
        assert_eq!(export.identifier(), "wayland:example:");
    }

    #[test]
    fn an_empty_wayland_handle_names_no_window() {
        let empty = ashpd::WindowIdentifier::from_xdg_foreign_exported(String::new());
        assert!(WindowExport::from_identifier(empty).is_none());
    }

    #[test]
    fn a_wayland_window_without_its_display_has_no_identifier() {
        let surface = std::ptr::NonNull::<std::ffi::c_void>::dangling();
        let wayland =
            RawWindowHandle::Wayland(raw_window_handle::WaylandWindowHandle::new(surface));
        assert!(export_window(&wayland, None).is_none());
    }
}
