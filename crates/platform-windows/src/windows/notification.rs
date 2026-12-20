//! Notifications through an icon in the notification area
//! (`Shell_NotifyIconW`), which Windows 10 and 11 show as they show a toast.
//!
//! The toast interface needs an application identity, which is a shortcut in
//! the Start menu or a key in the registry. ArcForge from its ZIP has
//! neither and must leave nothing behind. An icon works for that copy and for
//! an installed one.
//!
//! Windows drops the text together with its icon. So the icon stays until the
//! user clicks it, comes back to ArcForge or quits, and somebody who was away
//! still sees that there was something.

use std::cell::Cell;
use std::os::windows::ffi::OsStrExt;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    ExtractIconExW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_LARGE_ICON,
    NIIF_USER, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NIN_BALLOONUSERCLICK, NIN_SELECT,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, EnumWindows,
    FindWindowW, GW_OWNER, GWL_EXSTYLE, GetForegroundWindow, GetMessageW, GetWindow,
    GetWindowLongPtrW, GetWindowThreadProcessId, HICON, HWND_MESSAGE, IDI_APPLICATION, IsIconic,
    IsWindowVisible, LoadIconW, MSG, PostQuitMessage, RegisterClassExW, SW_RESTORE,
    SetForegroundWindow, SetTimer, ShowWindow, WM_APP, WM_TIMER, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};
use windows_sys::core::BOOL;

use super::wide;

/// The icon's messages to its window.
const WM_ICON: u32 = WM_APP + 1;
/// The only icon of each window.
const ICON: u32 = 1;
/// How long the text is shown at least, also while ArcForge is in front.
const SHOWN: Duration = Duration::from_secs(10);
const LOOK_EVERY: u32 = 1000;

/// The windows whose icons are in the notification area.
static ICONS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

thread_local! {
    static SINCE: Cell<Option<Instant>> = const { Cell::new(None) };
    static OWNER: Cell<Option<crate::OwnerWindow>> = const { Cell::new(None) };
}

fn icons() -> std::sync::MutexGuard<'static, Vec<isize>> {
    // Nothing panics while the lock is held; a poisoned list is still whole.
    ICONS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why no notification can be shown, or `None` when one can.
pub fn notifications_unavailable() -> Option<String> {
    let taskbar = wide("Shell_TrayWnd");
    // SAFETY: the class name is NUL terminated and lives through the call.
    let found = unsafe { FindWindowW(taskbar.as_ptr(), null()) };
    found
        .is_null()
        .then(|| "Windows has no taskbar here".to_owned())
}

/// Show a notification, with its icon on a thread of its own.
pub fn notify(title: &str, body: &str, owner: Option<crate::OwnerWindow>) -> Result<(), String> {
    let (title, body) = (title.to_owned(), body.to_owned());
    let (sender, shown) = channel();
    std::thread::Builder::new()
        .name("arcforge-notification".into())
        .spawn(move || {
            // Each icon has its own message loop. Capture the window before
            // the shell can deliver a click, even during registration.
            OWNER.set(owner);
            run(&title, &body, &sender);
        })
        .map_err(|error| format!("the notification could not start: {error}"))?;
    shown
        .recv()
        .unwrap_or_else(|_| Err("the notification ended early".into()))
}

/// Take the icons away when ArcForge quits. Windows would keep them until
/// the pointer passes over them.
pub fn remove_notifications() {
    for window in icons().drain(..) {
        // SAFETY: the data names an icon of this process; one that is gone
        // makes the call fail without harm.
        unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_of(window as HWND)) };
    }
}

fn icon_of(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: ICON,
        ..NOTIFYICONDATAW::default()
    }
}

/// Copy as much of `text` as fits, cut between characters, with its NUL.
fn copy<const SIZE: usize>(text: &str, into: &mut [u16; SIZE]) {
    let mut units: Vec<u16> = text.encode_utf16().collect();
    if units.len() >= SIZE {
        let mut end = SIZE - 2;
        // Not between the halves of a surrogate pair.
        if (0xdc00..0xe000).contains(&units[end]) {
            end -= 1;
        }
        units.truncate(end);
        units.push(0x2026); // …
    }
    into[..units.len()].copy_from_slice(&units);
}

/// The large and the small icon of this program.
fn own_icons() -> [HICON; 2] {
    let mut icons: [HICON; 2] = [null_mut(); 2];
    if let Ok(program) = std::env::current_exe() {
        let path: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
        let [large, small] = &mut icons;
        // SAFETY: the path is NUL terminated, and each pointer has room for
        // the one icon asked for.
        unsafe { ExtractIconExW(path.as_ptr(), 0, large, small, 1) };
    }
    icons
}

fn run(title: &str, body: &str, shown: &Sender<Result<(), String>>) {
    let window = match create_window() {
        Ok(window) => window,
        Err(error) => {
            let _ = shown.send(Err(error));
            return;
        }
    };
    let [large, small] = own_icons();
    let mut data = icon_of(window);
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP | NIF_INFO;
    data.uCallbackMessage = WM_ICON;
    data.hIcon = if small.is_null() {
        // SAFETY: a stock icon, which is shared and never destroyed.
        unsafe { LoadIconW(null_mut(), IDI_APPLICATION) }
    } else {
        small
    };
    data.hBalloonIcon = large;
    data.dwInfoFlags = if large.is_null() {
        NIIF_USER
    } else {
        NIIF_USER | NIIF_LARGE_ICON
    };
    copy("ArcForge", &mut data.szTip);
    copy(title, &mut data.szInfoTitle);
    copy(body, &mut data.szInfo);
    // SAFETY: the data is complete, its texts are NUL terminated, and the
    // window and the icons live until the icon is removed below.
    let added = unsafe { Shell_NotifyIconW(NIM_ADD, &data) } != 0;
    if added {
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        // SAFETY: as above, for the icon that was just added.
        unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) };
        icons().push(window as isize);
        let _ = shown.send(Ok(()));
        SINCE.set(Some(Instant::now()));
        wait(window);
        icons().retain(|icon| *icon != window as isize);
        // SAFETY: the icon of this window; gone already it makes no harm.
        unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
    } else {
        // SAFETY: reads the calling thread's last error.
        let error = unsafe { GetLastError() };
        let _ = shown.send(Err(format!(
            "Windows did not take the notification (error {error})"
        )));
    }
    for icon in [large, small] {
        if !icon.is_null() {
            // SAFETY: `ExtractIconExW` gave it to this thread, and no icon of
            // the notification area uses it any more.
            unsafe { DestroyIcon(icon) };
        }
    }
    // SAFETY: the window belongs to this thread.
    unsafe { DestroyWindow(window) };
}

fn create_window() -> Result<HWND, String> {
    let class = wide("ArcForgeNotification");
    // SAFETY: the module of the running program.
    let instance = unsafe { GetModuleHandleW(null()) };
    let description = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(procedure),
        hInstance: instance,
        lpszClassName: class.as_ptr(),
        ..WNDCLASSEXW::default()
    };
    // SAFETY: the description and its name live through both calls. A class
    // that exists already makes the first one fail, and the second finds it.
    let window = unsafe {
        RegisterClassExW(&description);
        CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            instance,
            null(),
        )
    };
    if window.is_null() {
        // SAFETY: reads the calling thread's last error.
        let error = unsafe { GetLastError() };
        return Err(format!("the notification has no window (error {error})"));
    }
    Ok(window)
}

/// Handle messages until the icon has done its work.
fn wait(window: HWND) {
    let mut message = MSG::default();
    // SAFETY: the window belongs to this thread, and the message lives
    // through each call.
    unsafe {
        SetTimer(window, 1, LOOK_EVERY, None);
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_ICON => {
            let event = (lparam as usize & 0xffff) as u32;
            if matches!(event, NIN_BALLOONUSERCLICK | NIN_SELECT) {
                bring_to_front();
                // SAFETY: ends the message loop of this thread.
                unsafe { PostQuitMessage(0) };
            }
            0
        }
        WM_TIMER => {
            let seen = SINCE.get().is_some_and(|since| since.elapsed() >= SHOWN);
            if seen && in_front() {
                // SAFETY: as above.
                unsafe { PostQuitMessage(0) };
            }
            0
        }
        // SAFETY: the default handling with the arguments Windows passed.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn is_own(window: HWND) -> bool {
    let mut process = 0;
    // SAFETY: a window that is gone gives no process.
    unsafe { GetWindowThreadProcessId(window, &mut process) };
    process == std::process::id()
}

fn in_front() -> bool {
    // SAFETY: no arguments; the answer may be null.
    let front = unsafe { GetForegroundWindow() };
    match live_owner() {
        Some(owner) => front == owner,
        None => is_own(front),
    }
}

/// Whether `window` is one of ArcForge's archive windows: one of this
/// process with a button in the taskbar. winit's event window is visible and
/// has no owner too, but it is a tool window that never takes the front;
/// above a minimized archive window it took the click of a notification
/// (#785).
fn is_archive_window(window: HWND) -> bool {
    // SAFETY: plain questions about a window of the system; one that is gone
    // gives no style.
    let (visible, owned, style) = unsafe {
        (
            IsWindowVisible(window) != 0,
            !GetWindow(window, GW_OWNER).is_null(),
            GetWindowLongPtrW(window, GWL_EXSTYLE) as u32,
        )
    };
    visible && !owned && style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) == 0 && is_own(window)
}

/// Show the archive window, as a click on any notification does. Windows
/// lets the program that got the click take the front.
fn bring_to_front() {
    let main = archive_window();
    // SAFETY: this window is in our own process. If it has just gone,
    // the calls fail.
    unsafe {
        if !main.is_null() {
            if IsIconic(main) != 0 {
                ShowWindow(main, SW_RESTORE);
            }
            SetForegroundWindow(main);
        }
    }
}

fn live_owner() -> Option<HWND> {
    OWNER
        .get()
        .map(|owner| owner as HWND)
        .filter(|window| is_archive_window(*window))
}

fn archive_window() -> HWND {
    if let Some(owner) = live_owner() {
        return owner;
    }
    // A window can close while its notification is still visible.
    unsafe extern "system" fn find(window: HWND, found: LPARAM) -> BOOL {
        if is_archive_window(window) {
            // SAFETY: `found` is the variable below, which outlives the
            // enumeration.
            unsafe { *(found as *mut HWND) = window };
            return 0;
        }
        1
    }
    let mut main: HWND = null_mut();
    // SAFETY: the callback gets the address of `main` during this call only.
    unsafe { EnumWindows(Some(find), std::ptr::from_mut(&mut main) as LPARAM) };
    main
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_cut_between_characters_and_keeps_its_end_mark() {
        let mut room = [0_u16; 8];
        let text = |room: &[u16]| {
            let end = room.iter().position(|unit| *unit == 0).unwrap();
            String::from_utf16(&room[..end]).unwrap()
        };
        copy("1234567", &mut room);
        assert_eq!(text(&room), "1234567");
        room.fill(0);
        copy("12345678", &mut room);
        assert_eq!(text(&room), "123456…");
        room.fill(0);
        // The sixth unit is the first half of a pair.
        copy("12345\u{1f5c2}678", &mut room);
        assert_eq!(text(&room), "12345…");
    }

    /// A minimized archive window comes to the front from a click, and
    /// winit's event window, which is visible and has no owner, does not.
    #[test]
    fn a_click_finds_the_archive_window_and_not_the_event_window() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            WS_EX_LAYERED, WS_EX_TRANSPARENT, WS_MINIMIZE, WS_OVERLAPPEDWINDOW, WS_POPUP,
            WS_VISIBLE,
        };
        let class = wide("STATIC");
        let title = wide("Field notes.zip - ArcForge");
        let window = |extended: u32, style: u32, title: *const u16| {
            // SAFETY: a top-level window of a system class, with no parent,
            // menu or creation data; the strings outlive the call. The error
            // is read on the same thread.
            let (window, error) = unsafe {
                let window = CreateWindowExW(
                    extended,
                    class.as_ptr(),
                    title,
                    style,
                    0,
                    0,
                    200,
                    100,
                    null_mut(),
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                );
                (window, GetLastError())
            };
            assert!(!window.is_null(), "no window: error {error}");
            window
        };
        // As winit makes it.
        let events = window(
            WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            WS_POPUP | WS_VISIBLE,
            null(),
        );
        let archive = window(
            0,
            WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_MINIMIZE,
            title.as_ptr(),
        );
        let sibling = window(
            0,
            WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_MINIMIZE,
            title.as_ptr(),
        );
        let found = (is_archive_window(events), is_archive_window(archive));
        // Two minimized archives can even have identical titles. Both
        // notifications must restore their own window regardless of Z order.
        let owners = [archive, sibling];
        let selected = owners.map(|owner| {
            OWNER.set(Some(owner as isize));
            archive_window()
        });
        OWNER.set(Some(events as isize));
        let fallback = archive_window();
        OWNER.set(None);
        // SAFETY: the windows of this test, destroyed on their thread.
        unsafe {
            DestroyWindow(events);
            DestroyWindow(archive);
            DestroyWindow(sibling);
        }
        assert_eq!(found, (false, true));
        assert_eq!(selected, owners);
        assert_ne!(fallback, events);
        assert!(!fallback.is_null());
    }

    /// Without a taskbar, as in a container, the reason comes before the
    /// archive work and as an error.
    #[test]
    fn a_session_without_a_taskbar_says_so() {
        if notifications_unavailable().is_some() {
            let error = notify("Title", "Body", None).unwrap_err();
            assert!(error.contains("did not take"), "{error}");
        }
    }
}
