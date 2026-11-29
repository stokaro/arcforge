//! The audited Win32 boundary: one `TaskDialogIndirect` call.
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

use super::{Alert, Answer, OwnerWindow};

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
