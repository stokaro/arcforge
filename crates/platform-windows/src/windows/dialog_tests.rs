//! Real dialogs on the test's own thread, driven from another thread with the
//! messages their controls receive from the keyboard.

use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{GetBkColor, GetDC, GetTextColor, ReleaseDC};
use windows_sys::Win32::UI::Controls::{IsThemeActive, TDM_CLICK_BUTTON};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    IsWindowEnabled, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, CB_GETCURSEL, CB_SHOWDROPDOWN, CreateWindowExW, DM_GETDEFID, DestroyWindow,
    EnumChildWindows, GUITHREADINFO, GW_ENABLEDPOPUP, GetClassNameW, GetDlgItem, GetGUIThreadInfo,
    GetWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IDCANCEL, IDOK,
    PostMessageW, SendMessageW, SetForegroundWindow, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN,
    WM_CTLCOLORDLG, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_KEYDOWN,
    WM_NEXTDLGCTL, WS_OVERLAPPED,
};

use super::extraction_conflicts::{
    self as conflicts, ExtractionConflictChange, ExtractionConflictChoice, ExtractionConflictEvent,
    ExtractionConflictForm, ExtractionConflictRow, ExtractionConflictUpdate,
};
use super::extraction_form::{self as form, ExtractionForm, ExtractionPolicyControl};
use super::extraction_progress::{
    self as progress, ExtractionProgressEvent, ExtractionProgressForm,
};
use super::form::{
    dark,
    tests::{bitmap, picture},
};
use super::open_path::open_path;
use crate::{
    Alert, AlertIcon, Answer, NewPasswordControls, OwnerWindow, PasswordPrompt, ask_password,
    show_alert,
};

const LIMIT: Duration = Duration::from_secs(10);

/// Tests share both keyboard focus and the process-wide form appearance.
/// Keep the same guard across windows when testing a change in appearance.
pub(super) struct Desktop {
    _guard: MutexGuard<'static, ()>,
}

impl Desktop {
    pub(super) fn acquire() -> Rc<Self> {
        static LOCK: Mutex<()> = Mutex::new(());
        Rc::new(Self {
            _guard: LOCK.lock().unwrap_or_else(PoisonError::into_inner),
        })
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // Reset before unlocking, including when a check panics.
        dark::set(false);
    }
}

fn owner() -> HWND {
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    // SAFETY: A plain window of a system class, owned by this test thread.
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            WS_OVERLAPPED,
            0,
            0,
            200,
            100,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        )
    };
    assert!(
        !window.is_null(),
        "the test could not create an owner window"
    );
    window
}

fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + LIMIT;
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The dialog that `owner` shows, once it runs its message loop.
fn dialog_of(owner: OwnerWindow) -> HWND {
    let owner = owner as HWND;
    let mut dialog = null_mut();
    until("the dialog", || {
        // SAFETY: Looks up the enabled window that `owner` currently owns.
        dialog = unsafe { GetWindow(owner, GW_ENABLEDPOPUP) };
        !dialog.is_null() && dialog != owner
    });
    dialog
}

fn item(dialog: HWND, id: u16) -> HWND {
    // SAFETY: Looks up a child of a live dialog.
    let item = unsafe { GetDlgItem(dialog, i32::from(id)) };
    assert!(!item.is_null(), "the dialog has no control {id}");
    item
}

fn send(window: HWND, message: u32, wparam: usize) -> isize {
    // SAFETY: The messages used here carry no pointers. The call returns once
    // the dialog thread has handled it.
    unsafe { SendMessageW(window, message, wparam, 0) }
}

/// Tell the dialog that the button `id` was pressed, as the button does.
/// `BM_CLICK` does nothing while another window is active.
fn press(dialog: HWND, id: u16) {
    let command = usize::from(id) | (BN_CLICKED as usize) << 16;
    // SAFETY: The message carries the handle of a live control.
    unsafe { SendMessageW(dialog, WM_COMMAND, command, item(dialog, id) as isize) };
}

fn focus(dialog: HWND, id: u16) {
    // SAFETY: A nonzero lparam says that wparam is the control's handle.
    unsafe { SendMessageW(dialog, WM_NEXTDLGCTL, item(dialog, id) as usize, 1) };
    assert_eq!(
        focused(dialog),
        item(dialog, id),
        "control {id} took no focus"
    );
}

/// The window that has the keyboard focus on the dialog's thread.
fn focused(dialog: HWND) -> HWND {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` states its size and receives plain handles.
    unsafe {
        let thread = GetWindowThreadProcessId(dialog, null_mut());
        assert_ne!(GetGUIThreadInfo(thread, &raw mut info), 0);
    }
    info.hwndFocus
}

fn enabled(window: HWND) -> bool {
    // SAFETY: Reads the state of a live control.
    unsafe { IsWindowEnabled(window) != 0 }
}

/// Run `show` on this thread while `drive` works with its dialog on another.
/// The dialog closes when `drive` ends, also when it panics.
fn with_dialog(show: impl FnOnce(OwnerWindow), drive: impl FnOnce(HWND) + Send) {
    struct Close(OwnerWindow);
    impl Drop for Close {
        fn drop(&mut self) {
            send(self.0 as HWND, WM_CLOSE, 0);
        }
    }
    let _desktop = Desktop::acquire();
    let owner = owner() as OwnerWindow;
    std::thread::scope(|scope| {
        let driver = scope.spawn(move || {
            let dialog = dialog_of(owner);
            let _close = Close(dialog as OwnerWindow);
            drive(dialog);
        });
        show(owner);
        if let Err(panic) = driver.join() {
            std::panic::resume_unwind(panic);
        }
    });
    // SAFETY: The window belongs to this thread and nothing uses it anymore.
    unsafe { DestroyWindow(owner as HWND) };
}

const SKIP: ExtractionConflictChoice = ExtractionConflictChoice {
    key: 0,
    label: "Skip",
};
const REPLACE: ExtractionConflictChoice = ExtractionConflictChoice {
    key: 1,
    label: "Replace",
};

/// A conflict list with one item, which has a choice.
fn one_conflict() -> ExtractionConflictForm {
    ExtractionConflictForm {
        heading: "Extract".into(),
        destination: "C:\\Archive".into(),
        summary: "1 item exists".into(),
        notice: String::new(),
        count: 1,
        row: Box::new(|_| {
            Some(ExtractionConflictRow {
                path: "guide.txt".into(),
                reason: "File exists",
                allowed: vec![SKIP, REPLACE],
                choice: Some(SKIP),
            })
        }),
        bulk_choices: vec![SKIP, REPLACE],
        update: ExtractionConflictUpdate {
            revision: 0,
            chosen: 1,
            can_continue: true,
            action: "Extract",
        },
    }
}

#[test]
fn canceling_a_conflict_list_brings_back_the_choice_that_applies() {
    let (edits, received) = mpsc::channel();
    let (updates, for_dialog) = mpsc::channel();
    let form = one_conflict();
    with_dialog(
        |owner| {
            conflicts::show_extraction_conflicts(owner, form, for_dialog, |event| {
                // A panic here would abort the process. Once the driver is
                // gone, the failed send closes the dialog instead.
                match event {
                    ExtractionConflictEvent::Edited { change, .. } => edits.send(change).is_ok(),
                    ExtractionConflictEvent::Opened { .. } => true,
                }
            })
            .unwrap();
        },
        move |dialog| {
            let _open = updates;
            for id in [conflicts::ROW_ACTION, conflicts::BULK_ACTION] {
                let list = item(dialog, id);
                let before = send(list, CB_GETCURSEL, 0);
                send(list, CB_SHOWDROPDOWN, 1);
                send(list, WM_KEYDOWN, usize::from(VK_DOWN));
                assert_ne!(
                    send(list, CB_GETCURSEL, 0),
                    before,
                    "the arrow key highlighted no other choice in list {id}"
                );
                send(list, WM_KEYDOWN, usize::from(VK_ESCAPE));
                assert_eq!(
                    send(list, CB_GETCURSEL, 0),
                    before,
                    "list {id} kept the choice that Escape canceled"
                );
                assert!(received.try_recv().is_err(), "Escape in list {id} chose");
            }
            assert!(
                !enabled(item(dialog, conflicts::APPLY)),
                "Apply is on without a choice for all items"
            );

            // Return still confirms the highlighted choice.
            let list = item(dialog, conflicts::ROW_ACTION);
            send(list, CB_SHOWDROPDOWN, 1);
            send(list, WM_KEYDOWN, usize::from(VK_DOWN));
            send(list, WM_KEYDOWN, usize::from(VK_RETURN));
            assert!(matches!(
                received.try_recv(),
                Ok(ExtractionConflictChange::Choose { row: 0, key: 1 })
            ));
        },
    );
}

#[test]
fn turning_off_the_focused_extract_button_moves_the_focus_to_the_folder_name() {
    let initial = ExtractionForm {
        expanded: false,
        revision: 0,
        heading: "Extract".into(),
        destination: "C:\\Archive".into(),
        destination_name: "Archive".into(),
        selected: 0,
        total: 1,
        all: true,
        new_folder: true,
        folder_name: "guide".into(),
        flatten: false,
        skip_empty: false,
        policies: Vec::new(),
        note: String::new(),
        limits: String::new(),
        action: "Extract",
        can_continue: true,
    };
    let (updates, for_dialog) = mpsc::channel();
    let refused = ExtractionForm {
        can_continue: false,
        ..initial.clone()
    };
    with_dialog(
        |owner| {
            form::show_extraction_form(owner, initial, for_dialog, |_| true).unwrap();
        },
        move |dialog| {
            let accept = item(dialog, IDOK as u16);
            focus(dialog, IDOK as u16);
            updates.send(refused).unwrap();
            until("the disabled Extract button", || !enabled(accept));
            assert_eq!(focused(dialog), item(dialog, form::NAME));
        },
    );
}

#[test]
fn canceling_an_extraction_leaves_the_focus_in_the_progress_dialog() {
    let initial = ExtractionProgressForm {
        heading: "Extracting",
        destination: "C:\\Archive".into(),
        phase: "Writing files",
        fraction: Some(500),
        counts: None,
        item: None,
        notice: "",
        can_cancel: true,
        can_background: false,
    };
    let (updates, for_dialog) = mpsc::channel();
    let (canceled, cancels) = mpsc::channel();
    let finishing = ExtractionProgressForm {
        can_cancel: false,
        ..initial.clone()
    };
    let resumed = initial.clone();
    with_dialog(
        |owner| {
            progress::show_extraction_progress(owner, initial, for_dialog, |event| {
                !matches!(event, ExtractionProgressEvent::Cancel) || canceled.send(()).is_ok()
            })
            .unwrap();
        },
        move |dialog| {
            let cancel = item(dialog, IDCANCEL as u16);
            focus(dialog, IDCANCEL as u16);

            // A step that cannot be canceled, and one that can again.
            updates.send(finishing).unwrap();
            until("the disabled Cancel button", || !enabled(cancel));
            assert_eq!(focused(dialog), item(dialog, progress::PHASE));
            updates.send(resumed).unwrap();
            until("the Cancel button", || enabled(cancel));
            until("the focus on Cancel", || focused(dialog) == cancel);

            press(dialog, IDCANCEL as u16);
            cancels.recv_timeout(LIMIT).unwrap();
            assert!(!enabled(cancel));
            assert_eq!(focused(dialog), item(dialog, progress::PHASE));
            drop(updates);
        },
    );
}

#[test]
fn extraction_background_button_posts_one_action_without_canceling() {
    let checking = ExtractionProgressForm {
        heading: "Checking the destination",
        destination: "C:\\Archive".into(),
        phase: "Checking filenames and destination",
        fraction: None,
        counts: None,
        item: None,
        notice: "",
        can_cancel: true,
        can_background: false,
    };
    let writing = ExtractionProgressForm {
        can_background: true,
        ..checking.clone()
    };
    let (updates, for_dialog) = mpsc::channel();
    let (notify, requests) = mpsc::channel();
    with_dialog(
        |owner| {
            progress::show_extraction_progress(owner, checking, for_dialog, |event| match event {
                ExtractionProgressEvent::Background => notify.send("background").is_ok(),
                ExtractionProgressEvent::Cancel => notify.send("cancel").is_ok(),
                #[cfg(feature = "native-capture")]
                ExtractionProgressEvent::Opened { .. } => true,
            })
            .unwrap();
        },
        move |dialog| {
            let background = item(dialog, progress::BACKGROUND);
            assert!(!enabled(background));
            press(dialog, progress::BACKGROUND);
            assert!(requests.try_recv().is_err());

            updates.send(writing).unwrap();
            until("the Continue in background button", || enabled(background));
            press(dialog, progress::BACKGROUND);
            assert_eq!(requests.recv_timeout(LIMIT).unwrap(), "background");
            press(dialog, IDCANCEL as u16);
            assert!(requests.try_recv().is_err());
            assert!(!enabled(background));
            drop(updates);
        },
    );
}

/// The user switches to another window and returns while a step cannot be
/// canceled. Where no window is active, the dialog keeps its focus throughout.
#[test]
fn tab_and_escape_reach_cancel_after_the_user_returns_to_the_progress_dialog() {
    for key in [VK_TAB, VK_ESCAPE] {
        let initial = ExtractionProgressForm {
            heading: "Extracting",
            destination: "C:\\Archive".into(),
            phase: "Writing files",
            fraction: Some(500),
            counts: None,
            item: None,
            notice: "",
            can_cancel: true,
            can_background: false,
        };
        let finishing = ExtractionProgressForm {
            can_cancel: false,
            ..initial.clone()
        };
        let resumed = initial.clone();
        let (updates, for_dialog) = mpsc::channel();
        let (canceled, cancels) = mpsc::channel();
        with_dialog(
            |owner| {
                progress::show_extraction_progress(owner, initial, for_dialog, |event| {
                    !matches!(event, ExtractionProgressEvent::Cancel) || canceled.send(()).is_ok()
                })
                .unwrap();
            },
            move |dialog| {
                let cancel = item(dialog, IDCANCEL as u16);
                focus(dialog, IDCANCEL as u16);
                let elsewhere = owner();
                // SAFETY: Both windows are live. A refused activation changes
                // nothing.
                unsafe { SetForegroundWindow(elsewhere) };
                updates.send(finishing).unwrap();
                until("the disabled Cancel button", || !enabled(cancel));
                // SAFETY: As above, and the window belongs to this thread.
                unsafe {
                    SetForegroundWindow(dialog);
                    DestroyWindow(elsewhere);
                }
                until("the focus in the dialog", || !focused(dialog).is_null());
                updates.send(resumed).unwrap();
                until("the Cancel button", || enabled(cancel));

                // The dialog manager handles the keys in the message queue.
                // SAFETY: The message carries a virtual key code.
                unsafe { PostMessageW(focused(dialog), WM_KEYDOWN, usize::from(key), 0) };
                if key == VK_TAB {
                    until("Tab to reach Cancel", || focused(dialog) == cancel);
                } else {
                    cancels.recv_timeout(LIMIT).unwrap();
                }
                drop(updates);
            },
        );
    }
}

/// Extract is the default button, stands left of Cancel and comes before it
/// in the Tab order, as in the form that the list follows.
#[test]
fn extract_comes_before_cancel_in_the_conflict_list() {
    let (updates, for_dialog) = mpsc::channel();
    with_dialog(
        |owner| {
            conflicts::show_extraction_conflicts(owner, one_conflict(), for_dialog, |_| true)
                .unwrap();
        },
        move |dialog| {
            let _open = updates;
            let (extract, cancel) = (item(dialog, IDOK as u16), item(dialog, IDCANCEL as u16));
            let [from_extract, from_cancel] = [extract, cancel].map(|button| {
                let mut rect = RECT::default();
                // SAFETY: Reads the place of a live control into `rect`.
                assert_ne!(unsafe { GetWindowRect(button, &raw mut rect) }, 0);
                rect
            });
            assert!(from_extract.right < from_cancel.left);
            assert_eq!(from_extract.top, from_cancel.top);
            assert_eq!(
                send(dialog, DM_GETDEFID, 0) & 0xffff,
                IDOK as isize,
                "Extract is not the default button"
            );
            focus(dialog, IDOK as u16);
            send(dialog, WM_NEXTDLGCTL, 0);
            assert_eq!(focused(dialog), cancel, "Tab skips Cancel after Extract");
        },
    );
}

/// The labels of the push buttons in a task dialog.
fn task_dialog_buttons(dialog: HWND) -> Vec<String> {
    unsafe extern "system" fn collect(window: HWND, found: LPARAM) -> i32 {
        let mut class = [0; 32];
        let mut label = [0; 64];
        // SAFETY: The buffers state their sizes, and `found` is the vector
        // that EnumChildWindows was given below.
        unsafe {
            let class_length = GetClassNameW(window, class.as_mut_ptr(), 32);
            let length = GetWindowTextW(window, label.as_mut_ptr(), 64);
            if String::from_utf16_lossy(&class[..class_length as usize]) == "Button" {
                let found = &mut *(found as *mut Vec<String>);
                found.push(String::from_utf16_lossy(&label[..length as usize]));
            }
        }
        1
    }
    let mut found = Vec::new();
    // SAFETY: The callback runs before this call returns, so the vector lives.
    unsafe { EnumChildWindows(dialog, Some(collect), &raw mut found as LPARAM) };
    found
}

/// A report has nothing to choose, such as why an archive was not moved after
/// its extraction (#802).
#[test]
fn a_report_opens_with_ok_as_its_only_button() {
    let report = Alert {
        caption: "ArcForge".into(),
        instruction: "Extracted “report.zip”, but one action after it was not done.".into(),
        content: "“report.zip” was kept: “Plan.txt” was skipped.".into(),
        buttons: Vec::new(),
        cancel: "OK".into(),
        default_button: None,
        icon: AlertIcon::Warning,
        details: None,
    };
    let mut answer = None;
    with_dialog(
        |owner| answer = Some(show_alert(&report, Some(owner), None)),
        |dialog| {
            until("the button", || !task_dialog_buttons(dialog).is_empty());
            assert_eq!(task_dialog_buttons(dialog), ["OK"]);
            send(dialog, TDM_CLICK_BUTTON as u32, IDCANCEL as usize);
        },
    );
    assert_eq!(answer, Some(Answer::Cancel));
}

/// Open each dialog that is made from a template, in the dark or the light
/// appearance.
fn each_dialog(look: bool, drive: impl Fn(&str, HWND) + Sync) {
    let drive = &drive;
    // A dialog ends with its sender, or when it is told to close.
    let shown = |name: &str, open: Box<dyn Send>, show: &dyn Fn(OwnerWindow)| {
        with_dialog(
            |owner| {
                dark::set(look);
                show(owner);
            },
            move |dialog| {
                let _open = open;
                drive(name, dialog);
            },
        );
    };
    let policy = |key, label| ExtractionPolicyControl {
        key,
        label,
        choices: vec!["Ask", "Skip", "Replace"],
        selected: 1,
    };
    let options = ExtractionForm {
        expanded: true,
        revision: 0,
        heading: "Extract archive".into(),
        destination: "C:\\Archive".into(),
        destination_name: "Archive".into(),
        selected: 0,
        total: 15,
        all: true,
        new_folder: false,
        folder_name: "guide".into(),
        flatten: true,
        skip_empty: false,
        policies: vec![
            policy(0, "If a &file exists"),
            policy(1, "If a fol&der exists"),
        ],
        note: "Ask reviews existing items before writing.".into(),
        limits: "No limits".into(),
        action: "Extract",
        can_continue: true,
    };
    let progress = ExtractionProgressForm {
        heading: "Extracting",
        destination: "C:\\Archive".into(),
        phase: "Writing files",
        fraction: Some(500),
        counts: Some("5 of 10 files".into()),
        item: Some("guide.txt".into()),
        notice: "",
        can_cancel: true,
        can_background: true,
    };
    let (open, updates) = mpsc::channel();
    let updates = std::cell::Cell::new(Some(updates));
    shown("options", Box::new(open), &|owner| {
        let updates = updates.take().unwrap();
        form::show_extraction_form(owner, options.clone(), updates, |_| true).unwrap();
    });
    let (open, updates) = mpsc::channel();
    let updates = std::cell::Cell::new(Some(updates));
    shown("conflicts", Box::new(open), &|owner| {
        let updates = updates.take().unwrap();
        conflicts::show_extraction_conflicts(owner, one_conflict(), updates, |_| true).unwrap();
    });
    let (open, updates) = mpsc::channel();
    let updates = std::cell::Cell::new(Some(updates));
    shown("progress", Box::new(open), &|owner| {
        let updates = updates.take().unwrap();
        progress::show_extraction_progress(owner, progress.clone(), updates, |_| true).unwrap();
    });
    shown("path", Box::new(()), &|owner| {
        open_path(owner, "C:\\Archive\\guide.zip".as_ref()).unwrap();
    });
    shown("password", Box::new(()), &|owner| {
        ask_password(
            Some(owner),
            &PasswordPrompt {
                title: "ArcForge",
                heading: "Choose a password for “guide.rar”.",
                detail: "ArcForge cannot recover it.",
                field: "Password",
                confirm: Some("Repeat"),
                accept: "OK",
                cancel: "Cancel",
                close_requested: None,
                remember: Some(("Remember in Credential Manager", true)),
                new_password: Some(NewPasswordControls {
                    suggest: "Suggest",
                    reveal: "Show password",
                    matching: "The passwords match.",
                    differing: "The passwords differ.",
                    make_suggestion: Box::new(|_| false),
                }),
            },
        );
    });
}

/// The dialogs take part in the dark appearance of the window that opens
/// them (#804).
#[test]
fn the_dialogs_are_dark_when_the_windows_are() {
    // The colors that `dialog` gives to a control which asks with `message`.
    fn colors(dialog: HWND, message: u32) -> [u32; 2] {
        // SAFETY: Both threads are in this process, so the DC is valid in
        // both, and it is released.
        unsafe {
            let dc = GetDC(dialog);
            SendMessageW(dialog, message, dc as usize, dialog as isize);
            let colors = [GetTextColor(dc), GetBkColor(dc)];
            ReleaseDC(dialog, dc);
            colors
        }
    }
    // How bright the part of the progress bar is that is not done yet.
    fn rest(dialog: HWND) -> u8 {
        let place = |window| {
            let mut place = RECT::default();
            // SAFETY: Reads the place of a window of this test.
            assert_ne!(unsafe { GetWindowRect(window, &raw mut place) }, 0);
            place
        };
        // SAFETY: The dialog is open, and the number is that of its bar.
        let bar = place(unsafe { GetDlgItem(dialog, i32::from(progress::PROGRESS)) });
        let all = place(dialog);
        // A BMP starts at the lowest line, after a header of 54 bytes.
        let row = all.bottom - 1 - (bar.top + bar.bottom) / 2;
        let at = 54 + 4 * (row * (all.right - all.left) + bar.right - 8 - all.left) as usize;
        *bitmap(dialog as OwnerWindow)[at..at + 3]
            .iter()
            .max()
            .unwrap()
    }
    // SAFETY: Reads a setting. Windows Server Core has no themes.
    let themes = unsafe { IsThemeActive() } != 0;
    let plain = [WM_CTLCOLORDLG, WM_CTLCOLORSTATIC, WM_CTLCOLORBTN];
    let fields = [WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX];
    each_dialog(true, |name, dialog| {
        for message in plain {
            assert_eq!(colors(dialog, message), [dark::TEXT, dark::BACK], "{name}");
        }
        for message in fields {
            assert_eq!(colors(dialog, message), [dark::TEXT, dark::FIELD], "{name}");
        }
        if themes && name == "progress" {
            assert!(rest(dialog) < 0x60, "{}", rest(dialog));
        }
    });
    each_dialog(false, |name, dialog| {
        for message in plain.into_iter().chain(fields) {
            assert_ne!(colors(dialog, message)[0], dark::TEXT, "{name}");
        }
        if themes && name == "progress" {
            assert!(rest(dialog) > 0xa0, "{}", rest(dialog));
        }
    });
}

/// Draw the dialogs into files, as `form_pictures` does with the windows.
#[test]
#[ignore = "writes pictures into the folder in ARCFORGE_FORM_PICTURES"]
fn dialog_pictures() {
    let folder = std::env::var_os("ARCFORGE_FORM_PICTURES").expect("ARCFORGE_FORM_PICTURES");
    let folder = std::path::PathBuf::from(folder);
    for (look, end) in [(false, ""), (true, "-dark")] {
        each_dialog(look, |name, dialog| {
            let file = folder.join(format!("dialog-{name}{end}.bmp"));
            picture(dialog as OwnerWindow, &file);
        });
    }
}
