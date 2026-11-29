//! The audited Win32 boundary: the `TaskDialogIndirect` call, the popup
//! menu calls, the message-only window that starts a menu and the thread
//! timer that closes it.
//!
//! Every pointer in the configuration refers to a UTF-16 buffer or button
//! array owned by this function's stack frame, which outlives the call.
//! `TaskDialogIndirect` does not retain them after it returns.

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TASKDIALOGCONFIG_1, TD_WARNING_ICON,
    TDF_ALLOW_DIALOG_CANCELLATION, TDF_POSITION_RELATIVE_TO_WINDOW, TaskDialogIndirect,
};
use windows_sys::Win32::UI::WindowsAndMessaging::IDCANCEL;
use windows_sys::core::BOOL;

use windows_sys::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, POINT, SetLastError, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuRadioItem, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    EndMenu, GWLP_HINSTANCE, GetSystemMetrics, GetWindowLongPtrW, HWND_MESSAGE, KillTimer,
    MF_BYCOMMAND, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassExW,
    SM_MENUDROPALIGNMENT, SetMenuDefaultItem, SetTimer, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WNDCLASSEXW,
};

use std::cell::{Cell, RefCell};

use super::{Alert, Answer, MenuItem, MenuRequest, OwnerWindow, menu_texts, radio_groups};

thread_local! {
    /// The menu waiting for the starter window's message.
    static PENDING_MENU: RefCell<Option<MenuRequest>> = const { RefCell::new(None) };
    /// This thread's message-only window that starts menus, once created.
    static STARTER: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
    /// The open menu's dismiss check.
    static DISMISS_MENU: RefCell<Option<Box<dyn Fn() -> bool>>> = const { RefCell::new(None) };
    /// Debug trace: the window of the open menu.
    static TRACE_OWNER: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
}

/// How often an open menu's dismiss check runs, in milliseconds.
const DISMISS_POLL_MS: u32 = 50;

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
        if cfg!(debug_assertions) {
            eprintln!(
                "arcforge menu debug: start message dispatched from\n{}",
                std::backtrace::Backtrace::force_capture()
            );
        }
        open_pending_menu();
        return 0;
    }
    // SAFETY: the default handling for every other message of this window,
    // with the arguments Windows passed.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// Track the pending menu, with its dismiss check polled by a thread timer.
fn open_pending_menu() {
    let Some(request) = PENDING_MENU.with(|pending| pending.borrow_mut().take()) else {
        return;
    };
    let poll = request.dismiss.map(|dismiss| {
        DISMISS_MENU.with(|slot| *slot.borrow_mut() = Some(dismiss));
        // SAFETY: A thread timer: no window, a new ID chosen by the system,
        // and the callback below. The menu's modal loop dispatches it.
        unsafe {
            SetTimer(
                std::ptr::null_mut(),
                0,
                DISMISS_POLL_MS,
                Some(poll_menu_dismiss),
            )
        }
    });
    if cfg!(debug_assertions) {
        TRACE_OWNER.with(|owner| owner.set(request.owner as HWND));
        eprintln!("arcforge menu debug: tracking, poll timer {poll:?}");
    }
    let choice = show_menu(request.owner, &request.items, request.point);
    if cfg!(debug_assertions) {
        eprintln!("arcforge menu debug: tracked {choice:?}");
    }
    if let Some(poll) = poll {
        if poll != 0 {
            // SAFETY: `poll` is the dismiss timer created above.
            unsafe { KillTimer(std::ptr::null_mut(), poll) };
        }
        DISMISS_MENU.with(|slot| slot.borrow_mut().take());
    }
    (request.done)(choice);
}

/// The dismiss timer: closes the open menu once its check says so.
unsafe extern "system" fn poll_menu_dismiss(_: HWND, _: u32, _: usize, _: u32) {
    let close = DISMISS_MENU.with(|slot| slot.borrow().as_ref().is_some_and(|dismiss| dismiss()));
    if cfg!(debug_assertions) {
        thread_local! {
            static TICKS: Cell<u64> = const { Cell::new(0) };
        }
        let tick = TICKS.with(|ticks| {
            ticks.set(ticks.get() + 1);
            ticks.get()
        });
        if tick <= 3 || tick.is_multiple_of(40) || close {
            eprintln!("arcforge menu debug: poll tick {tick} close={close}");
        }
        if tick == 5 {
            let owner = TRACE_OWNER.with(Cell::get);
            eprintln!("arcforge menu debug: painting the owner synchronously");
            // SAFETY: debug trace; `owner` is the open menu's window.
            unsafe {
                windows_sys::Win32::Graphics::Gdi::RedrawWindow(
                    owner,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    windows_sys::Win32::Graphics::Gdi::RDW_INTERNALPAINT
                        | windows_sys::Win32::Graphics::Gdi::RDW_UPDATENOW,
                )
            };
            eprintln!("arcforge menu debug: synchronous paint returned");
        }
    }
    if close {
        // SAFETY: EndMenu closes the calling thread's active menu, the one
        // `show_menu` tracks; it takes no arguments.
        unsafe { EndMenu() };
    }
}

/// Custom button IDs start above the predefined `IDOK`..`IDCONTINUE` range.
const FIRST_BUTTON: i32 = 100;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(super) fn show_alert(alert: &Alert, owner: Option<OwnerWindow>) -> Answer {
    let caption = wide(&alert.caption);
    let instruction = wide(&alert.instruction);
    let content = wide(&alert.content);
    let labels: Vec<Vec<u16>> = alert.buttons.iter().map(|label| wide(label)).collect();
    let cancel = wide(&alert.cancel);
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
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        dwCommonButtons: 0,
        pszWindowTitle: caption.as_ptr(),
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: if alert.warning {
                TD_WARNING_ICON
            } else {
                std::ptr::null()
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
        pszExpandedInformation: std::ptr::null(),
        pszExpandedControlText: std::ptr::null(),
        pszCollapsedControlText: std::ptr::null(),
        Anonymous2: TASKDIALOGCONFIG_1 {
            pszFooterIcon: std::ptr::null(),
        },
        pszFooter: std::ptr::null(),
        pfCallback: None,
        lpCallbackData: 0,
        cxWidth: 0,
    };
    let mut chosen = 0;
    let mut radio = 0;
    let mut verification: BOOL = 0;
    // SAFETY: `config` and every buffer it points to live until this call
    // returns; the out pointers refer to local integers.
    let result = unsafe { TaskDialogIndirect(&config, &mut chosen, &mut radio, &mut verification) };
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

/// Build a popup menu, track it, and destroy it. Item IDs are the index plus
/// one, since 0 means that nothing was chosen.
fn show_menu(owner: OwnerWindow, items: &[MenuItem], point: (i32, i32)) -> Option<usize> {
    let hwnd = owner as HWND;
    let texts: Vec<Option<Vec<u16>>> = menu_texts(items)
        .into_iter()
        .map(|text| text.map(|text| wide(&text)))
        .collect();
    // SAFETY: CreatePopupMenu takes no arguments and returns a menu handle,
    // null on failure.
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return None;
    }
    let mut default = None;
    for (index, (item, text)) in items.iter().zip(&texts).enumerate() {
        let (flags, text) = match (item, text) {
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
                    default = Some(index + 1);
                }
                (flags, text.as_ptr())
            }
            _ => (MF_SEPARATOR, std::ptr::null()),
        };
        // SAFETY: `menu` is the live menu created above; `text` is null for
        // a separator or a NUL-terminated buffer in `texts`, which outlives
        // the call. AppendMenuW copies the string.
        unsafe { AppendMenuW(menu, flags, index + 1, text) };
    }
    for (first, last, chosen) in radio_groups(items) {
        // SAFETY: `menu` is live and the IDs are items appended above.
        // CheckMenuRadioItem gives the chosen item a radio dot and clears
        // the others in the run.
        unsafe { CheckMenuRadioItem(menu, first, last, chosen, MF_BYCOMMAND) };
    }
    if let Some(id) = default.and_then(|id| u32::try_from(id).ok()) {
        // SAFETY: `menu` is live and `id` is an item appended above.
        unsafe { SetMenuDefaultItem(menu, id, 0) };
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
    let chosen = unsafe {
        TrackPopupMenuEx(
            menu,
            align | TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            screen.x,
            screen.y,
            hwnd,
            std::ptr::null(),
        )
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
        .filter(|index| *index < items.len())
}
