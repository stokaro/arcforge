//! The audited Win32 boundary: the `TaskDialogIndirect` call, the password
//! dialog, the popup menu calls, the message-only window that starts a
//! menu, the thread timer that closes it, the uxtheme calls that choose the
//! menus' appearance, the shell's association handlers for Open with, the
//! common item Save dialog with its type list, the form windows with their
//! system controls, and the window station and processor queries of the
//! startup failure report.
//!
//! Every pointer in the configuration refers to a UTF-16 buffer or button
//! array owned by this function's stack frame, which outlives the call.
//! `TaskDialogIndirect` does not retain them after it returns.

pub mod archive_folders;
mod caption_menu;
mod outbound_drag;
pub use outbound_drag::{ArchiveDrag, DropCompletion, PreparedDrop, VirtualContent, VirtualFile};

mod contrast;
pub mod desktop_open;
mod dialog_focus;
mod dialog_template;
#[cfg(test)]
mod dialog_tests;
#[cfg(any(test, arcforge_explorer_dll))]
mod explorer_command;
mod extraction_conflicts;
mod extraction_form;
mod extraction_progress;
mod form;
mod menu_bar;
mod open_path;
mod password;
mod process;
mod save_dialog;
mod session_end;
mod title_bar;
#[cfg(feature = "winui")]
pub mod winui;

pub use contrast::{system_contrast_colors, system_text_size_percent};
pub use extraction_conflicts::{
    ExtractionConflictChange, ExtractionConflictChoice, ExtractionConflictEvent,
    ExtractionConflictExit, ExtractionConflictForm, ExtractionConflictRow,
    ExtractionConflictUpdate, show_extraction_conflicts,
};
pub use extraction_form::{
    ExtractionForm, ExtractionFormChange, ExtractionFormEvent, ExtractionFormExit,
    ExtractionPolicyControl, show_extraction_form,
};
pub use extraction_progress::{
    ExtractionProgressEvent, ExtractionProgressForm, show_extraction_progress,
};
pub use form::FormWindow;
pub use menu_bar::DesktopMenuBar;
pub use open_path::open_path;
pub(crate) use password::ask_password;
pub(crate) use process::{runs_on_arm, window_station_is_visible};
pub(crate) use save_dialog::save_file;
pub use session_end::SessionEnd;
pub use title_bar::{
    CaptionButtons, TitleBar, TitleBarMetrics, WindowSpace, system_frame_moving, window_space,
};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TASKDIALOGCONFIG_1, TD_ERROR_ICON,
    TD_WARNING_ICON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_CALLBACK_TIMER,
    TDF_POSITION_RELATIVE_TO_WINDOW, TDM_CLICK_BUTTON, TDN_TIMER, TaskDialogIndirect,
};
use windows_sys::Win32::UI::WindowsAndMessaging::IDCANCEL;
use windows_sys::core::BOOL;

use windows_sys::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, POINT, SetLastError, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, ClientToScreen, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, HBITMAP, RDW_INTERNALPAINT, RDW_UPDATENOW, RedrawWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuRadioItem, CreateMenu, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyMenu, EndMenu, GWLP_HINSTANCE, GetSystemMetrics, GetWindowLongPtrW, HMENU, HWND_MESSAGE,
    KillTimer, MENUITEMINFOW, MF_BYCOMMAND, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR,
    MF_STRING, MIIM_BITMAP, PostMessageW, RegisterClassExW, SM_MENUDROPALIGNMENT,
    SPI_GETCLIENTAREAANIMATION, SendMessageW, SetMenuDefaultItem, SetMenuItemInfoW, SetTimer,
    SystemParametersInfoW, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTALIGN,
    TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WNDCLASSEXW,
};

use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows_sys::core::PCSTR;

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    Alert, AlertIcon, Answer, Application, MenuAppearance, MenuItem, MenuRequest, OwnerWindow,
    lines, menu_texts, positions, radio_groups_at,
};

/// Reuse the calling terminal for explicit command-line output from the GUI.
pub fn attach_command_line_console() {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;

    // SAFETY: These APIs query process handles or attach to the parent console.
    // When the caller redirects either stream, keep its inherited handles.
    unsafe {
        let has_stream = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].into_iter().any(|id| {
            let handle = GetStdHandle(id);
            !handle.is_null() && handle != INVALID_HANDLE_VALUE
        });
        if !has_stream {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

/// Whether Windows has disabled client-area animation.
pub fn reduce_motion() -> bool {
    let mut animations_enabled = 1_i32;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one Win32 BOOL to a valid
    // pointer. Neither the pointer nor its lifetime escapes the call.
    let found = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&raw mut animations_enabled).cast(),
            0,
        )
    };
    found != 0 && animations_enabled == 0
}

thread_local! {
    /// The menu waiting for the starter window's message.
    static PENDING_MENU: RefCell<Option<MenuRequest>> = const { RefCell::new(None) };
    /// This thread's message-only window that starts menus, once created.
    static STARTER: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
    /// The open menu's window, dismiss check and frame check.
    static OPEN_MENU: RefCell<Option<OpenMenu>> = const { RefCell::new(None) };
}

/// How often an open menu's dismiss check runs, in milliseconds.
const MENU_POLL_MS: u32 = 50;

/// What the poll timer checks while a menu is open.
struct OpenMenu {
    owner: HWND,
    dismiss: Option<Box<dyn Fn() -> bool>>,
    wants_frame: Option<Box<dyn Fn() -> bool>>,
}

/// Asks the starter window to open the pending menu.
const WM_OPEN_MENU: u32 = WM_APP + 1;

pub(super) fn open_menu(request: MenuRequest) {
    let owner = request.owner;
    let replaced = PENDING_MENU.with(|pending| pending.borrow_mut().replace(request));
    if replaced.is_some() {
        // Its message is still queued and opens the newer request. The
        // replaced request gets no answer: the caller keeps one answer slot,
        // and a None for the old menu would be taken as the new menu's
        // dismissal.
        return;
    }
    let starter = starter(owner);
    if starter.is_null() {
        eprintln!(
            "arcforge: cannot create the window that starts menus: {}",
            std::io::Error::last_os_error()
        );
    }
    // A posted message is retrieved before WM_PAINT and WM_TIMER, so the
    // menu opens on the next pass of the thread's message loop even while
    // the window repaints, and outside the handler that called us.
    // SAFETY: `starter` is this thread's live message-only window.
    let posted = !starter.is_null() && unsafe { PostMessageW(starter, WM_OPEN_MENU, 0, 0) } != 0;
    if !posted && let Some(request) = PENDING_MENU.with(|pending| pending.borrow_mut().take()) {
        (request.done)(None);
    }
}

/// This thread's message-only window for starting menus, created on first
/// use with the owner window's module; null if it cannot be created.
fn starter(owner: OwnerWindow) -> HWND {
    STARTER.with(|starter| {
        if !starter.get().is_null() {
            return starter.get();
        }
        let class = wide("ArcForgeMenuStarter");
        // SAFETY: `owner` is the app's window on this thread; the module
        // handle it reports outlives the process's windows.
        let instance = unsafe { GetWindowLongPtrW(owner as HWND, GWLP_HINSTANCE) } as HINSTANCE;
        let description = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(starter_procedure),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..WNDCLASSEXW::default()
        };
        // SAFETY: `description` and the class name it points to outlive the
        // call, which copies them. A class that already exists makes it
        // return 0, and CreateWindowExW below still finds it.
        unsafe { RegisterClassExW(&description) };
        // SAFETY: a message-only window (parent HWND_MESSAGE) of the class
        // registered above, with no title, menu or creation data.
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        starter.set(window);
        window
    })
}

/// The starter window's procedure: opens the pending menu on request.
unsafe extern "system" fn starter_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_OPEN_MENU {
        open_pending_menu();
        return 0;
    }
    // SAFETY: the default handling for every other message of this window,
    // with the arguments Windows passed.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// Track the pending menu, with its checks polled by a thread timer.
fn open_pending_menu() {
    let Some(request) = PENDING_MENU.with(|pending| pending.borrow_mut().take()) else {
        return;
    };
    let polled = request.dismiss.is_some() || request.wants_frame.is_some();
    let poll = polled.then(|| {
        OPEN_MENU.with(|slot| {
            *slot.borrow_mut() = Some(OpenMenu {
                owner: request.owner as HWND,
                dismiss: request.dismiss,
                wants_frame: request.wants_frame,
            });
        });
        // Keep a moving caption highlight within one 60 Hz frame.
        let interval = if matches!(request.trigger, Some(super::MenuTrigger::Headings(_))) {
            16
        } else {
            MENU_POLL_MS
        };
        // SAFETY: A thread timer: no window, a new ID chosen by the system,
        // and the callback below. The menu's modal loop dispatches it.
        unsafe { SetTimer(std::ptr::null_mut(), 0, interval, Some(poll_menu)) }
    });
    let choice = show_menu(
        request.owner,
        &request.items,
        request.point,
        request.trigger,
        #[cfg(feature = "native-capture")]
        request.inspect_open_with.as_deref(),
    );
    if let Some(poll) = poll {
        if poll != 0 {
            // SAFETY: `poll` is the timer created above.
            unsafe { KillTimer(std::ptr::null_mut(), poll) };
        }
        OPEN_MENU.with(|slot| slot.borrow_mut().take());
    }
    (request.done)(choice);
}

/// The poll timer: closes the open menu once its dismiss check says so,
/// and otherwise paints the owner when the app wants a frame. The menu's
/// loop dispatches this timer but not the internal paint request winit
/// makes for a redraw, so only a paint sent from here reaches the window.
unsafe extern "system" fn poll_menu(_: HWND, _: u32, _: usize, _: u32) {
    let (close, paint) = OPEN_MENU.with(|slot| {
        let slot = slot.borrow();
        let Some(menu) = slot.as_ref() else {
            return (false, None);
        };
        let close = menu.dismiss.as_ref().is_some_and(|dismiss| dismiss());
        let paint = menu
            .wants_frame
            .as_ref()
            .is_some_and(|wants| wants())
            .then_some(menu.owner);
        (close, paint)
    });
    if close {
        // SAFETY: EndMenu closes the calling thread's active menu, the one
        // `show_menu` tracks; it takes no arguments.
        unsafe { EndMenu() };
    } else if let Some(owner) = paint {
        caption_menu::allow_frame(owner);
        // SAFETY: `owner` is the app's window on this thread. With
        // RDW_UPDATENOW the window procedure paints before this returns;
        // the borrow of OPEN_MENU above has ended, so the frame it draws
        // may use this module again.
        unsafe {
            RedrawWindow(
                owner,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_INTERNALPAINT | RDW_UPDATENOW,
            )
        };
    }
}

/// The first build where uxtheme's export 135 is `SetPreferredAppMode`
/// (Windows 10 version 1903). Builds 17763 to 18361 export
/// `AllowDarkModeForApp(BOOL)` under that number instead.
const PREFERRED_APP_MODE_BUILD: u32 = 18362;
/// uxtheme's unnamed exports: `SetPreferredAppMode(PreferredAppMode)` and
/// `FlushMenuThemes()`.
const SET_PREFERRED_APP_MODE: u16 = 135;
const FLUSH_MENU_THEMES: u16 = 136;

/// Values of uxtheme's `PreferredAppMode`.
const FORCE_DARK: i32 = 2;
const FORCE_LIGHT: i32 = 3;

type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
type FlushMenuThemes = unsafe extern "system" fn();

/// The Windows 10 or 11 build number, which `GetVersionExW` would hide
/// from an executable without a compatibility manifest.
fn windows_build() -> Option<u32> {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..OSVERSIONINFOW::default()
    };
    // SAFETY: `info` is a local OSVERSIONINFOW with its size set, which
    // RtlGetVersion fills in and does not keep.
    let status = unsafe { RtlGetVersion(&mut info) };
    (status >= 0 && info.dwMajorVersion == 10).then_some(info.dwBuildNumber)
}

/// The Windows version as Settings > System > About names it.
pub(super) fn system_name() -> String {
    match windows_build() {
        // Windows 11 keeps major version 10; its builds start at 22000.
        Some(build) if build >= 22000 => format!("Windows 11 (build {build})"),
        Some(build) => format!("Windows 10 (build {build})"),
        None => "Windows".to_owned(),
    }
}

pub(super) fn set_menu_appearance(appearance: MenuAppearance) -> bool {
    if windows_build().is_none_or(|build| build < PREFERRED_APP_MODE_BUILD) {
        return false;
    }
    let name = wide("uxtheme.dll");
    // SAFETY: `name` is a NUL-terminated UTF-16 buffer that outlives the
    // call; the search is limited to System32. comctl32 has loaded uxtheme
    // already, so this takes another reference, which is kept for the
    // functions below.
    let module = unsafe {
        LoadLibraryExW(
            name.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return false;
    }
    // An export number passed in place of a name, as MAKEINTRESOURCEA does.
    let by_number = |number: u16| number as usize as PCSTR;
    // SAFETY: `module` is the loaded uxtheme; GetProcAddress takes export
    // numbers below 0x10000 in the name argument.
    let (Some(set_mode), Some(flush)) = (unsafe {
        (
            GetProcAddress(module, by_number(SET_PREFERRED_APP_MODE)),
            GetProcAddress(module, by_number(FLUSH_MENU_THEMES)),
        )
    }) else {
        return false;
    };
    // SAFETY: from build 18362 on, uxtheme's exports 135 and 136 have these
    // signatures (see win32-darkmode, Windows Terminal and Notepad++); the
    // build was checked above.
    let (set_mode, flush) = unsafe {
        (
            std::mem::transmute::<unsafe extern "system" fn() -> isize, SetPreferredAppMode>(
                set_mode,
            ),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, FlushMenuThemes>(flush),
        )
    };
    let mode = match appearance {
        MenuAppearance::System => 0,
        MenuAppearance::Light => FORCE_LIGHT,
        MenuAppearance::Dark => FORCE_DARK,
    };
    // SAFETY: both take plain values and keep nothing; FlushMenuThemes makes
    // menus opened from now on use the new mode.
    unsafe {
        set_mode(mode);
        flush();
    }
    // The form windows follow the menus.
    form::dark::set(appearance == MenuAppearance::Dark);
    true
}

/// Custom button IDs start above the predefined `IDOK`..`IDCONTINUE` range.
const FIRST_BUTTON: i32 = 100;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn poll_alert_dismissal(
    window: HWND,
    notification: u32,
    _wparam: WPARAM,
    _lparam: LPARAM,
    data: isize,
) -> windows_sys::core::HRESULT {
    if notification == TDN_TIMER as u32 {
        // SAFETY: Only TaskDialogIndirect invokes this callback. Its borrowed
        // dismissal flag stays alive for the whole call.
        let close_requested = unsafe { &*(data as *const AtomicBool) };
        if close_requested.load(Ordering::Acquire) {
            // SAFETY: This notification is on the dialog's own thread and
            // supplies that dialog's current HWND and a valid Cancel button.
            unsafe { SendMessageW(window, TDM_CLICK_BUTTON as u32, IDCANCEL as WPARAM, 0) };
        }
    }
    0
}

pub(super) fn show_alert(
    alert: &Alert,
    owner: Option<OwnerWindow>,
    close_requested: Option<&AtomicBool>,
) -> Answer {
    let closing = || close_requested.is_some_and(|flag| flag.load(Ordering::Acquire));
    if closing() {
        return Answer::Cancel;
    }
    let caption = wide(&alert.caption);
    let instruction = wide(&alert.instruction);
    let content = wide(&alert.content);
    let labels: Vec<Vec<u16>> = alert.buttons.iter().map(|label| wide(label)).collect();
    let cancel = wide(&alert.cancel);
    let details = alert.details.as_deref().map(wide);
    let (see, hide) = (wide("See details"), wide("Hide details"));
    let Ok(count) = u32::try_from(labels.len() + 1) else {
        return Answer::Unavailable("too many alert buttons".into());
    };
    // Cancel is a custom button with the IDCANCEL ID, after the others as
    // Windows places it, so its label is in the alert's language.
    let buttons: Vec<TASKDIALOG_BUTTON> = labels
        .iter()
        .zip(FIRST_BUTTON..)
        .chain(std::iter::once((&cancel, IDCANCEL)))
        .map(|(label, id)| TASKDIALOG_BUTTON {
            nButtonID: id,
            pszButtonText: label.as_ptr(),
        })
        .collect();
    let default = match alert.default_button {
        None => IDCANCEL,
        Some(index) => match i32::try_from(index) {
            Ok(index) => FIRST_BUTTON + index,
            Err(_) => return Answer::Unavailable("invalid default button".into()),
        },
    };
    let config = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner.map_or(std::ptr::null_mut(), |hwnd| hwnd as HWND),
        hInstance: std::ptr::null_mut(),
        // Escape and the close box report IDCANCEL; the dialog is centered
        // on its owner rather than on the monitor.
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION
            | TDF_POSITION_RELATIVE_TO_WINDOW
            | close_requested.map_or(0, |_| TDF_CALLBACK_TIMER),
        dwCommonButtons: 0,
        pszWindowTitle: caption.as_ptr(),
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: match alert.icon {
                AlertIcon::None => std::ptr::null(),
                AlertIcon::Warning => TD_WARNING_ICON,
                AlertIcon::Error => TD_ERROR_ICON,
            },
        },
        pszMainInstruction: instruction.as_ptr(),
        pszContent: content.as_ptr(),
        cButtons: count,
        pButtons: buttons.as_ptr(),
        nDefaultButton: default,
        cRadioButtons: 0,
        pRadioButtons: std::ptr::null(),
        nDefaultRadioButton: 0,
        pszVerificationText: std::ptr::null(),
        pszExpandedInformation: details
            .as_ref()
            .map_or(std::ptr::null(), |text| text.as_ptr()),
        pszExpandedControlText: if details.is_some() {
            hide.as_ptr()
        } else {
            std::ptr::null()
        },
        pszCollapsedControlText: if details.is_some() {
            see.as_ptr()
        } else {
            std::ptr::null()
        },
        Anonymous2: TASKDIALOGCONFIG_1 {
            pszFooterIcon: std::ptr::null(),
        },
        pszFooter: std::ptr::null(),
        pfCallback: close_requested.map(|_| poll_alert_dismissal as _),
        lpCallbackData: close_requested.map_or(0, |flag| std::ptr::from_ref(flag) as isize),
        cxWidth: 0,
    };
    let mut chosen = 0;
    let mut radio = 0;
    let mut verification: BOOL = 0;
    // SAFETY: `config` and every buffer it points to live until this call
    // returns; the out pointers refer to local integers.
    let result = unsafe { TaskDialogIndirect(&config, &mut chosen, &mut radio, &mut verification) };
    if closing() {
        return Answer::Cancel;
    }
    if result != 0 {
        return Answer::Unavailable(format!(
            "TaskDialogIndirect failed with HRESULT {result:#010x}"
        ));
    }
    match chosen {
        IDCANCEL => Answer::Cancel,
        id => match usize::try_from(id - FIRST_BUTTON) {
            Ok(index) if index < labels.len() => Answer::Button(index),
            // An unknown result keeps the document, like Cancel.
            _ => Answer::Cancel,
        },
    }
}

/// Build a popup menu, track it, and destroy it. An item's ID is its
/// position in the walk `MenuItem::Submenu` describes, plus one, since 0
/// means that nothing was chosen.
fn show_menu(
    owner: OwnerWindow,
    items: &[MenuItem],
    point: (i32, i32),
    trigger: Option<super::MenuTrigger>,
    #[cfg(feature = "native-capture")] inspect_open_with: Option<
        &dyn Fn(super::MenuBitmapEvidence),
    >,
) -> Option<usize> {
    let hwnd = owner as HWND;
    let mut images = MenuImages::default();
    let menu = build_menu(items, 0, &mut images, false)?;
    #[cfg(feature = "native-capture")]
    if let Some(inspect) = inspect_open_with
        && let Some(evidence) = measure_open_with(hwnd, menu, items)
    {
        inspect(evidence);
    }
    // SAFETY: GetSystemMetrics takes an index and has no other inputs.
    let align = if unsafe { GetSystemMetrics(SM_MENUDROPALIGNMENT) } != 0 {
        TPM_RIGHTALIGN
    } else {
        TPM_LEFTALIGN
    };
    let mut screen = POINT {
        x: point.0,
        y: point.1,
    };
    // SAFETY: `hwnd` is the app's own window; `screen` is a local POINT.
    unsafe { ClientToScreen(hwnd, &mut screen) };
    // SAFETY: SetLastError only sets this thread's error code, so a 0 from
    // TrackPopupMenuEx below reports its own error rather than an older one.
    unsafe { SetLastError(0) };
    // SAFETY: `menu` is live and owned here, `hwnd` is the calling thread's
    // window, and TPMPARAMS is optional. With TPM_RETURNCMD the result is
    // the chosen ID, or 0; TPM_NONOTIFY sends no WM_COMMAND to the window.
    let chosen = if let Some(trigger) = trigger {
        caption_menu::track(hwnd, menu, trigger, align)
    } else {
        unsafe {
            TrackPopupMenuEx(
                menu,
                align | TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                screen.x,
                screen.y,
                hwnd,
                std::ptr::null(),
            )
        }
    };
    if chosen == 0 {
        // 0 is also a dismissed menu, which leaves no error.
        let error = std::io::Error::last_os_error();
        if error.raw_os_error().is_some_and(|code| code != 0) {
            eprintln!("arcforge: the context menu failed: {error}");
        }
    }
    // SAFETY: The menu was created above and is not attached to a window.
    unsafe { DestroyMenu(menu) };
    usize::try_from(chosen)
        .ok()
        .and_then(|id| id.checked_sub(1))
        .filter(|index| *index < lines(items))
}

#[cfg(feature = "native-capture")]
fn measure_open_with(
    owner: HWND,
    parent: HMENU,
    items: &[MenuItem],
) -> Option<super::MenuBitmapEvidence> {
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetMenuItemCount, GetSubMenu};

    let position = items.iter().position(|item| {
        matches!(
            item, MenuItem::Submenu { title, .. } if title == "Open with"
        )
    })?;
    // SAFETY: The caller owns the live menu and window. build_menu
    // appends items in order, and the submenu is borrowed from parent.
    let menu = unsafe { GetSubMenu(parent, i32::try_from(position).ok()?) };
    if menu.is_null() {
        return None;
    }
    // SAFETY: Both handles are live and borrowed for these queries.
    let (count, dpi) = unsafe { (GetMenuItemCount(menu), GetDpiForWindow(owner)) };
    let bitmaps = (0..u32::try_from(count).ok()?)
        .filter_map(|position| menu_bitmap_dimensions(menu, position).map(|size| (position, size)))
        .collect();
    Some(super::MenuBitmapEvidence {
        parent_menu_handle: parent as usize as u64,
        menu_handle: menu as usize as u64,
        application_dpi: dpi,
        bitmaps,
    })
}

#[cfg(any(test, feature = "native-capture"))]
fn menu_bitmap_dimensions(menu: HMENU, position: u32) -> Option<[i32; 2]> {
    use windows_sys::Win32::Graphics::Gdi::{BITMAP, GetObjectW};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetMenuItemInfoW;

    let mut info = MENUITEMINFOW {
        cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_BITMAP,
        ..Default::default()
    };
    // SAFETY: The caller keeps the menu and any bitmaps it references
    // alive. The size-tagged structure is a valid out parameter.
    if unsafe { GetMenuItemInfoW(menu, position, 1, &mut info) } == 0
        || matches!(info.hbmpItem as isize, -1..=11)
    {
        return None;
    }
    let mut image = BITMAP::default();
    let size = std::mem::size_of::<BITMAP>() as i32;
    // SAFETY: The menu holds an application-owned bitmap. The initialized
    // BITMAP can receive size bytes and is borrowed only for this call.
    let read = unsafe { GetObjectW(info.hbmpItem, size, (&raw mut image).cast()) };
    (read == size).then_some([image.bmWidth, image.bmHeight])
}

/// A popup menu of one level of `items`, the first at position `first`,
/// with its submenus attached. The caller destroys it; DestroyMenu also
/// destroys the attached submenus.
fn build_menu(
    items: &[MenuItem],
    first: usize,
    images: &mut MenuImages,
    menu_bar: bool,
) -> Option<HMENU> {
    let positions = positions(items, first);
    let texts: Vec<Option<Vec<u16>>> = menu_texts(items)
        .into_iter()
        .map(|text| text.map(|text| wide(&text)))
        .collect();
    // SAFETY: CreatePopupMenu takes no arguments and returns a menu handle,
    // null on failure.
    let menu = unsafe {
        if menu_bar {
            CreateMenu()
        } else {
            CreatePopupMenu()
        }
    };
    if menu.is_null() {
        return None;
    }
    let mut default = None;
    for ((item, text), position) in items.iter().zip(&texts).zip(&positions) {
        let id = position + 1;
        let (flags, new_item, text) = match (item, text) {
            (
                MenuItem::Item {
                    enabled,
                    checked,
                    radio,
                    default: is_default,
                    ..
                },
                Some(text),
            ) => {
                let mut flags = MF_STRING;
                if !enabled {
                    flags |= MF_GRAYED;
                }
                // Radio items are checked below, as a group.
                if *checked && !radio {
                    flags |= MF_CHECKED;
                }
                if *is_default {
                    default = Some(id);
                }
                (flags, id, text.as_ptr())
            }
            (MenuItem::Submenu { enabled, items, .. }, Some(text)) => {
                let Some(submenu) = build_menu(items, id, images, false) else {
                    // SAFETY: `menu` was created above and is not attached.
                    unsafe { DestroyMenu(menu) };
                    return None;
                };
                let mut flags = MF_STRING | MF_POPUP;
                if !enabled {
                    flags |= MF_GRAYED;
                }
                // With MF_POPUP the item's ID is the submenu's handle.
                (flags, submenu as usize, text.as_ptr())
            }
            _ => (MF_SEPARATOR, id, std::ptr::null()),
        };
        // SAFETY: `menu` is the live menu created above; `text` is null for
        // a separator or a NUL-terminated buffer in `texts`, which outlives
        // the call. AppendMenuW copies the string, and with MF_POPUP takes
        // ownership of the submenu handle.
        if unsafe { AppendMenuW(menu, flags, new_item, text) } == 0 {
            // SAFETY: Failure leaves a submenu unattached. Its parent menu
            // still owns and destroys the earlier successful children.
            unsafe {
                if flags & MF_POPUP != 0 {
                    DestroyMenu(new_item as HMENU);
                }
                DestroyMenu(menu);
            }
            return None;
        }
        if let MenuItem::Item {
            icon: Some(icon), ..
        } = item
            && let Ok(id) = u32::try_from(id)
        {
            images.attach(menu, id, icon);
        }
    }
    for (first, last, chosen) in radio_groups_at(items, &positions) {
        // SAFETY: `menu` is live and the IDs are items appended above.
        // CheckMenuRadioItem gives the chosen item a radio dot and clears
        // the others in the run.
        unsafe { CheckMenuRadioItem(menu, first, last, chosen, MF_BYCOMMAND) };
    }
    if let Some(id) = default.and_then(|id| u32::try_from(id).ok()) {
        // SAFETY: `menu` is live and `id` is an item appended above.
        unsafe { SetMenuDefaultItem(menu, id, 0) };
    }
    Some(menu)
}

/// Menu item bitmaps remain alive through tracking and menu destruction.
#[derive(Default)]
struct MenuImages(Vec<HBITMAP>);

impl MenuImages {
    fn attach(&mut self, menu: HMENU, id: u32, bgra: &[u8]) {
        let Ok(side) = u16::try_from((bgra.len() / 4).isqrt()) else {
            return;
        };
        let pixels = usize::from(side);
        if !file_icons::MENU_ICON_SIDES.contains(&side) || bgra.len() != 4 * pixels * pixels {
            return;
        }
        let side = i32::from(side);
        let description = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side,
                biHeight: -side,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = std::ptr::null_mut();
        // SAFETY: The size-tagged header describes a 32-bit top-down DIB.
        // Windows allocates its backing storage and sets the out pointer.
        let bitmap = unsafe {
            CreateDIBSection(
                std::ptr::null_mut(),
                &description,
                DIB_RGB_COLORS,
                &mut pixels,
                std::ptr::null_mut(),
                0,
            )
        };
        if bitmap.is_null() {
            return;
        }
        self.0.push(bitmap);
        if pixels.is_null() {
            return;
        }
        let info = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_BITMAP,
            hbmpItem: bitmap,
            ..Default::default()
        };
        // SAFETY: The DIB allocation is at least the checked image length.
        // The menu keeps the borrowed HBITMAP until it is destroyed.
        unsafe {
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), pixels.cast(), bgra.len());
            SetMenuItemInfoW(menu, id, 0, &info);
        }
    }
}

impl Drop for MenuImages {
    fn drop(&mut self) {
        for bitmap in self.0.drain(..) {
            // SAFETY: The containing menu was already destroyed.
            unsafe { DeleteObject(bitmap) };
        }
    }
}

#[cfg(test)]
mod menu_image_tests {
    use super::*;

    #[test]
    fn native_menu_keeps_the_requested_shell_icon_dimensions() {
        for side in [16, 20, 24, 32, 80] {
            let item = MenuItem::Item {
                title: "Test association handler".into(),
                shortcut: None,
                enabled: true,
                checked: false,
                radio: false,
                default: false,
                icon: Some(vec![255; 4 * side * side].into()),
                access_key: None,
            };
            let mut images = MenuImages::default();
            let menu = build_menu(&[item], 0, &mut images, false).expect("native popup menu");
            let dimensions = menu_bitmap_dimensions(menu, 0);
            // SAFETY: This test still owns the live menu. Destroy it before
            // releasing the bitmaps it references.
            unsafe { DestroyMenu(menu) };
            assert_eq!(
                dimensions,
                Some([side as i32; 2]),
                "menu bitmap at {side}px"
            );
        }
    }
}

// Open with: the shell's association handlers. windows-sys declares the
// functions but not the COM interfaces, so the three interfaces used here
// are declared by hand, in vtable order from shobjidl_core.h. Only the
// methods called are typed; each vtable stops after the last of them.

use std::ffi::c_void;
use std::mem::MaybeUninit;
use std::ptr::NonNull;
use windows_sys::Win32::Foundation::{E_POINTER, S_OK};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows_sys::Win32::UI::Shell::{
    ASSOC_FILTER_RECOMMENDED, ASSOCF_INIT_IGNOREUNKNOWN, ASSOCF_NOTRUNCATE,
    ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW, BHID_DataObject, OAIF_ALLOW_REGISTRATION,
    OAIF_EXEC, OAIF_REGISTER_EXT, OPENASINFO, SHAssocEnumHandlers, SHCreateItemFromParsingName,
    SHOpenWithDialog,
};
use windows_sys::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
    SHFILEOPSTRUCTW, SHFileOperationW,
};
use windows_sys::core::{GUID, HRESULT, PWSTR};

const IID_ISHELLITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
const IID_IDATAOBJECT: GUID = GUID::from_u128(0x0000010e_0000_0000_c000_000000000046);
/// HRESULT_FROM_WIN32(ERROR_CANCELLED), the chooser closed without a choice.
const CANCELLED: HRESULT = 0x8007_04C7_u32 as HRESULT;
/// COM was already initialized on this thread in another mode.
const RPC_E_CHANGED_MODE: HRESULT = 0x8001_0106_u32 as HRESULT;

#[repr(C)]
struct IUnknownVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IEnumAssocHandlersVtbl {
    unknown: IUnknownVtbl,
    next: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void, *mut u32) -> HRESULT,
}

#[repr(C)]
struct IAssocHandlerVtbl {
    unknown: IUnknownVtbl,
    get_name: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    get_ui_name: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    get_icon_location: unsafe extern "system" fn(*mut c_void, *mut PWSTR, *mut i32) -> HRESULT,
    is_recommended: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    make_default: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    invoke: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
struct IShellItemVtbl {
    unknown: IUnknownVtbl,
    bind_to_handler: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const GUID,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT,
}

/// One reference to a COM object, released on drop. The pointer is never
/// null: a `Com` exists only for a reference a call actually handed back.
struct Com(NonNull<c_void>);

impl Com {
    /// Own the interface reference that `call` writes through its out
    /// pointer. The pointer is read only when the call returned S_OK, and a
    /// null one is refused, so a failed call never yields a `Com`.
    ///
    /// # Safety
    /// When `call` returns S_OK it must have written an owned interface
    /// pointer through its argument, as COM out parameters do.
    unsafe fn receive(call: impl FnOnce(*mut *mut c_void) -> HRESULT) -> Result<Self, HRESULT> {
        let mut out = MaybeUninit::<*mut c_void>::uninit();
        let result = call(out.as_mut_ptr());
        if result != S_OK {
            return Err(result);
        }
        // SAFETY: The call succeeded, so it wrote the pointer.
        let pointer = unsafe { out.assume_init() };
        NonNull::new(pointer).map(Self).ok_or(E_POINTER)
    }

    /// The interface pointer, for passing as `this` or as an argument.
    fn raw(&self) -> *mut c_void {
        self.0.as_ptr()
    }

    /// The object's vtable, read as `V`.
    ///
    /// # Safety
    /// The object must implement an interface whose vtable starts with `V`.
    unsafe fn vtable<V>(&self) -> &V {
        // SAFETY: The pointer is non-null and refers to a live COM object,
        // whose first field is its vtable pointer; the caller names an
        // interface the object implements. The vtable outlives every
        // reference to the object.
        unsafe { self.0.cast::<&V>().read() }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: Every COM interface starts with IUnknown; this releases
        // the one reference `Com` owns.
        unsafe { (self.vtable::<IUnknownVtbl>().release)(self.raw()) };
    }
}

/// COM for this thread, single-threaded as the shell's handlers expect,
/// for as long as the value lives.
struct ComApartment(bool);

impl ComApartment {
    fn enter() -> Result<Self, String> {
        // SAFETY: The reserved pointer must be null; balanced in Drop when
        // the call succeeded (S_OK or S_FALSE).
        let result = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
        match result {
            0 | 1 => Ok(Self(true)),
            // Another library chose the mode; COM is usable as it is.
            RPC_E_CHANGED_MODE => Ok(Self(false)),
            error => Err(format!("COM could not start ({error:#010x})")),
        }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Balances the successful CoInitializeEx above, on the
            // same thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// Take a string the shell allocated with CoTaskMemAlloc.
///
/// # Safety
/// `text` is null or a NUL-terminated UTF-16 string from CoTaskMemAlloc,
/// owned by the caller.
unsafe fn take_string(text: PWSTR) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: The caller passes a NUL-terminated string.
    let length = (0..)
        .take_while(|index| unsafe { *text.add(*index) } != 0)
        .count();
    // SAFETY: `length` units precede the terminator found above.
    let value = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
    // SAFETY: The caller owns the allocation, which is not used again.
    unsafe { CoTaskMemFree(text as *const c_void) };
    Some(value)
}

/// The handlers for `extension` (".txt"), each with its name and shown name.
fn handlers(extension: &str) -> Result<Vec<(Com, String, String)>, String> {
    let extension = wide(extension);
    // SAFETY: `extension` is NUL-terminated and outlives the call, which
    // hands back an IEnumAssocHandlers reference on success.
    let list = unsafe {
        Com::receive(|list| SHAssocEnumHandlers(extension.as_ptr(), ASSOC_FILTER_RECOMMENDED, list))
    }
    .map_err(|result| format!("The shell listed no applications ({result:#010x})"))?;
    let mut found = Vec::new();
    // A misbehaving handler list ends after 64 items, named or not, rather
    // than never.
    for _ in 0..64 {
        let mut fetched = 0;
        // SAFETY: `list` is an IEnumAssocHandlers. Next asked for one item
        // returns S_OK only when it wrote that IAssocHandler reference, and
        // S_FALSE at the end of the list.
        let handler = unsafe {
            Com::receive(|handler| {
                (list.vtable::<IEnumAssocHandlersVtbl>().next)(list.raw(), 1, handler, &mut fetched)
            })
        };
        let Ok(handler) = handler else {
            break;
        };
        if fetched != 1 {
            break;
        }
        // SAFETY: `handler` is an IAssocHandler. Each getter hands back a
        // CoTaskMemAlloc string that take_string frees.
        let (name, shown) = unsafe {
            let vtable = handler.vtable::<IAssocHandlerVtbl>();
            let mut name = std::ptr::null_mut();
            let mut shown = std::ptr::null_mut();
            let named = (vtable.get_name)(handler.raw(), &mut name);
            let showed = (vtable.get_ui_name)(handler.raw(), &mut shown);
            (
                take_string(name).filter(|_| named == 0),
                take_string(shown).filter(|_| showed == 0),
            )
        };
        if let (Some(name), Some(shown)) = (name, shown) {
            found.push((handler, name, shown));
        }
    }
    Ok(found)
}

fn extension(name: &str) -> Option<String> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let (stem, extension) = base.rsplit_once('.')?;
    (!stem.is_empty() && !extension.is_empty()).then(|| format!(".{extension}"))
}

/// The friendly name of the type's default application.
fn default_name(extension: &str) -> Option<String> {
    let extension = wide(extension);
    let mut buffer = vec![0u16; 512];
    let mut length = buffer.len() as u32;
    // SAFETY: `extension` is NUL-terminated; `buffer` holds `length` units
    // and AssocQueryStringW writes at most that many, terminator included.
    let result = unsafe {
        AssocQueryStringW(
            ASSOCF_INIT_IGNOREUNKNOWN | ASSOCF_NOTRUNCATE,
            ASSOCSTR_FRIENDLYAPPNAME,
            extension.as_ptr(),
            std::ptr::null(),
            buffer.as_mut_ptr(),
            &mut length,
        )
    };
    if result != 0 {
        return None;
    }
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..end])).filter(|name| !name.is_empty())
}

pub(super) fn applications_for(
    name: &str,
    icon_pixels: Option<u16>,
) -> Result<Vec<Application>, String> {
    let Some(extension) = extension(name) else {
        return Ok(Vec::new());
    };
    let _apartment = ComApartment::enter()?;
    let default = default_name(&extension);
    Ok(handlers(&extension)?
        .into_iter()
        .map(|(handler, id, name)| Application {
            default: default.as_deref() == Some(name.as_str()),
            icon: icon_pixels.and_then(|pixels| association_icon(&handler, pixels)),
            id,
            name,
        })
        .collect())
}

fn association_icon(handler: &Com, icon_pixels: u16) -> Option<std::sync::Arc<[u8]>> {
    let mut location = std::ptr::null_mut();
    let mut index = 0;
    // SAFETY: handler is an IAssocHandler. Its optional returned string is
    // owned by this call and take_string releases it through CoTaskMemFree.
    let result = unsafe {
        (handler.vtable::<IAssocHandlerVtbl>().get_icon_location)(
            handler.raw(),
            &mut location,
            &mut index,
        )
    };
    let location = unsafe { take_string(location) }.filter(|_| result == S_OK)?;
    file_icons::application_icon(&location, index, icon_pixels).map(Into::into)
}

fn shell_parsing_path(path: std::path::PathBuf) -> std::path::PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Component, Prefix};

    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return path;
    };
    let conventional = match prefix.kind() {
        Prefix::VerbatimDisk(_) => {
            let wide: Vec<_> = path.as_os_str().encode_wide().collect();
            OsString::from_wide(&wide[4..])
        }
        Prefix::VerbatimUNC(..) => {
            let mut wide = vec![u16::from(b'\\'); 2];
            wide.extend(path.as_os_str().encode_wide().skip(8));
            OsString::from_wide(&wide)
        }
        _ => return path,
    };
    let conventional = std::path::PathBuf::from(conventional);

    // Shell parsing names use the ordinary drive or UNC spelling. Verbatim
    // paths suppress Win32 name normalization, so check the resolved spelling
    // before removing the prefix. A trailing dot can name a different file.
    if std::fs::canonicalize(&path).is_ok_and(|original| {
        std::fs::canonicalize(&conventional).is_ok_and(|resolved| original == resolved)
    }) {
        conventional
    } else {
        path
    }
}

fn shell_item_from_file(file: &std::path::Path) -> Result<Com, String> {
    use std::os::windows::ffi::OsStrExt;

    // Archive paths use forward slashes. The Shell needs native separators
    // even when the file system APIs can already open the temporary copy.
    let native_path = std::path::absolute(file)
        .map_err(|error| format!("The file path could not be resolved: {error}"))?;
    let parsing_path = shell_parsing_path(native_path);
    let mut path: Vec<u16> = parsing_path.as_os_str().encode_wide().collect();
    if path.contains(&0) {
        return Err("The file path contains a null character".into());
    }
    path.push(0);
    // SAFETY: `path` is NUL-terminated and outlives the call, which hands
    // back an IShellItem reference on success.
    unsafe {
        Com::receive(|item| {
            SHCreateItemFromParsingName(path.as_ptr(), std::ptr::null_mut(), &IID_ISHELLITEM, item)
        })
    }
    .map_err(|result| format!("The file could not be found ({result:#010x})"))
}

#[cfg(test)]
#[test]
fn shell_opens_a_file_with_mixed_path_separators() {
    // Use this test binary as a real file without starting a handler.
    let file = std::env::current_exe().unwrap();
    let parent = file.parent().unwrap();
    let mut relative = parent.file_name().unwrap().to_os_string();
    relative.push("/");
    relative.push(file.file_name().unwrap());
    let mixed = parent.parent().unwrap().join(relative);
    assert!(mixed.is_file());

    let _apartment = ComApartment::enter().unwrap();
    assert!(shell_item_from_file(&mixed).is_ok());
}

#[cfg(test)]
#[test]
fn shell_opens_a_canonicalized_file() {
    // The Windows recovery root comes from canonicalize. Resolve an
    // existing file the same way without running an associated app.
    let file = std::env::current_exe().unwrap().canonicalize().unwrap();
    let _apartment = ComApartment::enter().unwrap();
    let _item = shell_item_from_file(&file).expect("the Shell should resolve the canonical file");
}

pub(super) fn open_with(
    file: &std::path::Path,
    listed_for: &str,
    application: &str,
) -> Result<(), String> {
    // The handler is found among those of the type it was listed for,
    // which is not the file's own type when it is opened by content.
    let extension = extension(listed_for).ok_or("The file has no extension")?;
    let _apartment = ComApartment::enter()?;
    let (handler, _, _) = handlers(&extension)?
        .into_iter()
        .find(|(_, id, _)| id == application)
        .ok_or("The application no longer opens this type")?;
    let item = shell_item_from_file(file)?;
    // SAFETY: `item` is an IShellItem; BindToHandler hands back an
    // IDataObject reference for it on success.
    let data = unsafe {
        Com::receive(|data| {
            (item.vtable::<IShellItemVtbl>().bind_to_handler)(
                item.raw(),
                std::ptr::null_mut(),
                &BHID_DataObject,
                &IID_IDATAOBJECT,
                data,
            )
        })
    }
    .map_err(|result| format!("The file could not be handed over ({result:#010x})"))?;
    // SAFETY: `handler` is an IAssocHandler and `data` a live IDataObject
    // for the file; Invoke borrows it for the call.
    let result =
        unsafe { (handler.vtable::<IAssocHandlerVtbl>().invoke)(handler.raw(), data.raw()) };
    if result != 0 {
        return Err(format!("The application did not start ({result:#010x})"));
    }
    Ok(())
}

pub(super) mod archive_icons;
mod default_apps;
mod notification;
mod recycle_warning;
mod reveal;
pub(super) use default_apps::{desktop_setup, open_default_apps};
pub(super) use notification::{notifications_unavailable, notify, remove_notifications};
pub(super) use reveal::reveal;

/// Move `path` to the Recycle Bin, as Explorer's Delete does. Where the
/// volume has no Recycle Bin, Windows asks before deleting for good.
pub(super) fn recycle(path: &std::path::Path, owner: Option<OwnerWindow>) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    // A list of paths, each NUL-terminated, ending with an empty one.
    let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut operation = SHFILEOPSTRUCTW {
        hwnd: owner.map_or(std::ptr::null_mut(), |owner| owner as HWND),
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        // Undo keeps the file in the Recycle Bin; the nuke warning asks
        // before a volume without one would delete it, overriding
        // NOCONFIRMATION for that case only.
        fFlags: (FOF_ALLOWUNDO
            | FOF_NOCONFIRMATION
            | FOF_WANTNUKEWARNING
            | FOF_SILENT
            | FOF_NOERRORUI) as u16,
        ..SHFILEOPSTRUCTW::default()
    };
    let _warning = recycle_warning::RecycleWarning::watch()?;
    // SAFETY: `operation` and the double-NUL-terminated `from` live until
    // the call returns; `hwnd` is the app's own window or null.
    let result = unsafe { SHFileOperationW(&mut operation) };
    if operation.fAnyOperationsAborted != 0 {
        Err("The file was not moved to the Recycle Bin".into())
    } else if result != 0 {
        Err(format!(
            "The file could not be moved to the Recycle Bin ({result:#x})"
        ))
    } else {
        Ok(())
    }
}

pub(super) fn choose_application(
    file: &std::path::Path,
    owner: Option<OwnerWindow>,
) -> Result<bool, String> {
    let _apartment = ComApartment::enter()?;
    let path = wide(&file.to_string_lossy());
    let info = OPENASINFO {
        pcszFile: path.as_ptr(),
        pcszClass: std::ptr::null(),
        // Explorer's Choose another app: open the file with the choice, and
        // let the user make it the default with the dialog's own checkbox.
        oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_REGISTER_EXT | OAIF_EXEC,
    };
    let owner = owner.map_or(std::ptr::null_mut(), |owner| owner as HWND);
    // SAFETY: `info` and `path` live until the call returns; `owner` is the
    // app's own window or null, which Windows does not dereference here.
    let result = unsafe { SHOpenWithDialog(owner, &info) };
    match result {
        0 => Ok(true),
        CANCELLED => Ok(false),
        error => Err(format!("The chooser could not open ({error:#010x})")),
    }
}
mod file_icons;
pub use file_icons::file_type_icon;
