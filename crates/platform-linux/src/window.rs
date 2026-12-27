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

#[cfg(target_os = "linux")]
fn x11_window(window: RawWindowHandle) -> Option<u32> {
    match window {
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok(),
        RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
        _ => None,
    }
}

/// Make `window` a dialog of `owner` for the X11 window manager, which keeps
/// it over its owner and hides both together. On Wayland it does nothing.
#[cfg(target_os = "linux")]
pub fn keep_x11_window_over(window: RawWindowHandle, owner: RawWindowHandle) {
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
    use x11rb::wrapper::ConnectionExt as _;

    let (Some(window), Some(owner)) = (x11_window(window), x11_window(owner)) else {
        return;
    };
    fn tie(window: u32, owner: u32) -> Result<(), Box<dyn std::error::Error>> {
        let (connection, _) = x11rb::connect(None)?;
        let atom = |name: &[u8]| -> Result<u32, Box<dyn std::error::Error>> {
            Ok(connection.intern_atom(false, name)?.reply()?.atom)
        };
        let (kind, dialog) = (
            atom(b"_NET_WM_WINDOW_TYPE")?,
            atom(b"_NET_WM_WINDOW_TYPE_DIALOG")?,
        );
        connection
            .change_property32(PropMode::REPLACE, window, kind, AtomEnum::ATOM, &[dialog])?
            .check()?;
        connection
            .change_property32(
                PropMode::REPLACE,
                window,
                AtomEnum::WM_TRANSIENT_FOR,
                AtomEnum::WINDOW,
                &[owner],
            )?
            .check()?;
        Ok(())
    }
    let started = std::thread::Builder::new()
        .name("arcforge-x11-owner".into())
        .spawn(move || {
            if let Err(error) = tie(window, owner) {
                eprintln!("arcforge: could not tie a window to its owner: {error}");
            }
        });
    if let Err(error) = started {
        eprintln!("arcforge: could not tie a window to its owner: {error}");
    }
}

/// Ask the X11 window manager to honor a launcher's user event on an open document.
/// Completing startup notification alone doesn't request activation of a mapped window.
#[cfg(target_os = "linux")]
pub fn focus_x11_from_startup_id(window: RawWindowHandle, startup_id: &str) {
    use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask};

    let (Some(window), Some(time)) = (x11_window(window), x11_startup_time(startup_id)) else {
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

/// The room for an X11 window.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug)]
pub struct X11Space {
    /// The part of the window's monitor that the desktop's panels leave
    /// free: left, top, width and height in pixels.
    pub work: [i32; 4],
    /// False while the window may still appear on another monitor. Its
    /// window manager chooses one when it shows the window.
    pub placed: bool,
}

/// None for another kind of window or a window manager that does not tell.
#[cfg(target_os = "linux")]
pub fn x11_space(window: RawWindowHandle) -> Option<X11Space> {
    use x11rb::protocol::randr::ConnectionExt as _;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, MapState, Window};

    let window = match window {
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok()?,
        RawWindowHandle::Xcb(handle) => handle.window.get(),
        _ => return None,
    };

    fn read(window: Window) -> Result<Option<X11Space>, Box<dyn std::error::Error>> {
        let (connection, _) = x11rb::connect(None)?;
        let size = connection.get_geometry(window)?.reply()?;
        let cardinals = |name: &[u8]| -> Result<Vec<i32>, Box<dyn std::error::Error>> {
            let atom = connection.intern_atom(false, name)?.reply()?.atom;
            let property = connection
                .get_property(false, size.root, atom, AtomEnum::CARDINAL, 0, 1024)?
                .reply()?;
            Ok(property
                .value32()
                .into_iter()
                .flatten()
                .filter_map(|value| i32::try_from(value).ok())
                .collect())
        };
        let areas = cardinals(b"_NET_WORKAREA")?;
        let desktop = cardinals(b"_NET_CURRENT_DESKTOP")?.first().copied();
        // Without it no window manager keeps windows off the panels.
        let Some(area) = desktop_area(&areas, desktop) else {
            return Ok(None);
        };
        let monitors = connection
            .randr_get_monitors(size.root, true)?
            .reply()?
            .monitors
            .iter()
            .map(|monitor| {
                [
                    i32::from(monitor.x),
                    i32::from(monitor.y),
                    i32::from(monitor.width),
                    i32::from(monitor.height),
                ]
            })
            .collect::<Vec<_>>();
        let shown = connection.get_window_attributes(window)?.reply()?.map_state;
        let space = |work| X11Space {
            work,
            placed: monitors.len() < 2 || shown == MapState::VIEWABLE,
        };
        let place = place_of(&connection, window, size.root)?;
        let Some(monitor) = monitor_of(&monitors, place) else {
            return Ok((area[2] > 0 && area[3] > 0).then_some(space(area)));
        };
        if monitors.len() == 1 {
            return Ok(common(area, monitor).map(space));
        }
        // GNOME and Cinnamon tell the area of each monitor. The top bar of
        // GNOME is not a window with a strut.
        let mutter = format!("_GTK_WORKAREAS_D{}", desktop.unwrap_or_default());
        if let Some(area) = largest_common(&cardinals(mutter.as_bytes())?, monitor) {
            return Ok(Some(space(area)));
        }
        let root = connection.get_geometry(size.root)?.reply()?;
        let panels = panels(&connection, size.root)?;
        Ok(without_panels(
            monitor,
            [i32::from(root.width), i32::from(root.height)],
            &panels,
        )
        .map(space))
    }

    read(window).ok().flatten()
}

/// The rectangle of an X11 window on the desktop, without its frame.
#[cfg(target_os = "linux")]
fn place_of(
    connection: &impl x11rb::protocol::xproto::ConnectionExt,
    window: u32,
    root: u32,
) -> Result<[i32; 4], Box<dyn std::error::Error>> {
    let size = connection.get_geometry(window)?.reply()?;
    let place = connection
        .translate_coordinates(window, root, 0, 0)?
        .reply()?;
    Ok([
        i32::from(place.dst_x),
        i32::from(place.dst_y),
        i32::from(size.width),
        i32::from(size.height),
    ])
}

/// A panel's rectangle and what it keeps free on the left, on the right, at
/// the top and at the bottom, counted from the edges of the whole desktop.
#[cfg(target_os = "linux")]
type Panel = ([i32; 4], [i32; 4]);

/// The windows that keep a part of the desktop for themselves.
#[cfg(target_os = "linux")]
fn panels(
    connection: &impl x11rb::protocol::xproto::ConnectionExt,
    root: u32,
) -> Result<Vec<Panel>, Box<dyn std::error::Error>> {
    use x11rb::protocol::xproto::AtomEnum;

    let atom = |name: &[u8]| -> Result<u32, Box<dyn std::error::Error>> {
        Ok(connection.intern_atom(false, name)?.reply()?.atom)
    };
    let windows: Vec<u32> = connection
        .get_property(
            false,
            root,
            atom(b"_NET_CLIENT_LIST")?,
            AtomEnum::WINDOW,
            0,
            4096,
        )?
        .reply()?
        .value32()
        .into_iter()
        .flatten()
        .collect();
    // The newer property starts with the same four numbers.
    let names = [atom(b"_NET_WM_STRUT_PARTIAL")?, atom(b"_NET_WM_STRUT")?];
    // Every question first, so many windows cost one round trip.
    let mut questions = Vec::new();
    for &window in &windows {
        for name in names {
            let question =
                connection.get_property(false, window, name, AtomEnum::CARDINAL, 0, 12)?;
            questions.push((window, question));
        }
    }
    let mut panels: Vec<(u32, Panel)> = Vec::new();
    for (window, question) in questions {
        // A window may close in between.
        let Ok(reply) = question.reply() else {
            continue;
        };
        let strut: Vec<i32> = reply
            .value32()
            .into_iter()
            .flatten()
            .filter_map(|value| i32::try_from(value).ok())
            .collect();
        let Some(strut) = strut.first_chunk::<4>().copied() else {
            continue;
        };
        if strut == [0; 4] || panels.last().is_some_and(|(last, _)| *last == window) {
            continue;
        }
        if let Ok(place) = place_of(connection, window, root) {
            panels.push((window, (place, strut)));
        }
    }
    Ok(panels.into_iter().map(|(_, panel)| panel).collect())
}

/// The rectangle of the current desktop in `_NET_WORKAREA`, which has four
/// numbers for each desktop.
#[cfg(target_os = "linux")]
fn desktop_area(areas: &[i32], desktop: Option<i32>) -> Option<[i32; 4]> {
    let desktop = desktop.and_then(|index| usize::try_from(index).ok());
    areas
        .as_chunks::<4>()
        .0
        .get(desktop.unwrap_or_default())
        .copied()
}

/// The part that two rectangles share.
#[cfg(target_os = "linux")]
fn common(a: [i32; 4], b: [i32; 4]) -> Option<[i32; 4]> {
    let left = a[0].max(b[0]);
    let top = a[1].max(b[1]);
    let right = (a[0] + a[2]).min(b[0] + b[2]);
    let bottom = (a[1] + a[3]).min(b[1] + b[3]);
    (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
}

#[cfg(target_os = "linux")]
fn surface([_, _, width, height]: [i32; 4]) -> i64 {
    i64::from(width) * i64::from(height)
}

/// The monitor that shows most of `window`, or the first one.
#[cfg(target_os = "linux")]
fn monitor_of(monitors: &[[i32; 4]], window: [i32; 4]) -> Option<[i32; 4]> {
    // The first of equals: `max_by_key` would take the last one.
    monitors
        .iter()
        .rev()
        .max_by_key(|monitor| common(**monitor, window).map_or(0, surface))
        .copied()
}

/// The largest part of `monitor` that one of the rectangles in `areas` covers.
#[cfg(target_os = "linux")]
fn largest_common(areas: &[i32], monitor: [i32; 4]) -> Option<[i32; 4]> {
    areas
        .as_chunks::<4>()
        .0
        .iter()
        .filter_map(|area| common(*area, monitor))
        .max_by_key(|area| surface(*area))
}

/// `monitor` without its panels. `_NET_WORKAREA` is one rectangle for the
/// whole desktop, so a panel on one monitor would take room from the others.
#[cfg(target_os = "linux")]
fn without_panels(monitor: [i32; 4], desktop: [i32; 2], panels: &[Panel]) -> Option<[i32; 4]> {
    let [mut left, mut top, width, height] = monitor;
    let [mut right, mut bottom] = [left + width, top + height];
    for (place, [from_left, from_right, from_top, from_bottom]) in panels {
        if common(*place, monitor).is_none() {
            continue;
        }
        // An edge of the panel that is not on this monitor says nothing here.
        let across = monitor[0] + 1..monitor[0] + width;
        let down = monitor[1] + 1..monitor[1] + height;
        if across.contains(from_left) {
            left = left.max(*from_left);
        }
        if across.contains(&(desktop[0] - from_right)) {
            right = right.min(desktop[0] - from_right);
        }
        if down.contains(from_top) {
            top = top.max(*from_top);
        }
        if down.contains(&(desktop[1] - from_bottom)) {
            bottom = bottom.min(desktop[1] - from_bottom);
        }
    }
    (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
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

    #[cfg(target_os = "linux")]
    #[test]
    fn the_work_area_is_the_part_of_the_windows_monitor_without_panels() {
        // Two desktops. The second one is current and has a panel at the top.
        let areas = [0, 0, 3200, 1080, 0, 32, 3200, 1048];
        assert_eq!(desktop_area(&areas, Some(1)), Some([0, 32, 3200, 1048]));
        assert_eq!(desktop_area(&areas, None), Some([0, 0, 3200, 1080]));
        assert_eq!(desktop_area(&areas, Some(2)), None);
        assert_eq!(desktop_area(&[], Some(0)), None);

        assert_eq!(
            common([0, 32, 1280, 768], [0, 0, 1280, 720]),
            Some([0, 32, 1280, 688])
        );
        assert_eq!(common([0, 0, 1280, 720], [1280, 0, 800, 600]), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_panel_takes_room_only_from_its_own_monitor() {
        // A laptop beside a larger display, with their tops in line. The
        // laptop has a panel at the bottom, the display one on its left.
        let laptop = [0, 0, 1366, 768];
        let display = [1366, 0, 2560, 1440];
        let desktop = [3926, 1440];
        let monitors = [laptop, display];
        assert_eq!(monitor_of(&monitors, [100, 100, 1280, 800]), Some(laptop));
        assert_eq!(monitor_of(&monitors, [1000, 100, 1280, 800]), Some(display));
        // A window that no monitor shows counts for the first one.
        assert_eq!(monitor_of(&monitors, [9000, 0, 1280, 800]), Some(laptop));
        assert_eq!(monitor_of(&[], [0, 0, 1, 1]), None);

        let panels = [
            ([0, 738, 1366, 30], [0, 0, 0, 702]),
            ([1366, 0, 48, 1440], [1414, 0, 0, 0]),
        ];
        assert_eq!(
            without_panels(laptop, desktop, &panels),
            Some([0, 0, 1366, 738])
        );
        assert_eq!(
            without_panels(display, desktop, &panels),
            Some([1414, 0, 2512, 1440])
        );
        // Panels at the top and on the right of the display.
        let panels = [
            ([1366, 0, 2560, 32], [0, 0, 32, 0]),
            ([3862, 32, 64, 1408], [0, 64, 0, 0]),
        ];
        assert_eq!(
            without_panels(display, desktop, &panels),
            Some([1366, 32, 2496, 1408])
        );
        assert_eq!(without_panels(laptop, desktop, &[]), Some(laptop));

        // GNOME names the free part of each monitor.
        let areas = [0, 32, 1366, 736, 1366, 0, 2560, 1440];
        assert_eq!(largest_common(&areas, laptop), Some([0, 32, 1366, 736]));
        assert_eq!(largest_common(&areas, display), Some(display));
        assert_eq!(largest_common(&[], display), None);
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
