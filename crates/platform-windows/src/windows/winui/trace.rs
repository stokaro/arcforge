//! Which code moves the keyboard. For the trial's log only.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HCBT_SETFOCUS, SetWindowsHookExW, UnhookWindowsHookEx, WH_CBT,
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn RtlCaptureStackBackTrace(
        skip: u32,
        count: u32,
        frames: *mut *mut c_void,
        hash: *mut u32,
    ) -> u16;
}

/// Log each window that gets the keyboard during `work`, with the libraries
/// on the stack.
pub(super) fn focus_changes(work: impl FnOnce() -> HWND) -> HWND {
    // SAFETY: A hook of this thread, removed below.
    unsafe {
        let hook = SetWindowsHookExW(
            WH_CBT,
            Some(on_change),
            std::ptr::null_mut(),
            GetCurrentThreadId(),
        );
        let result = work();
        if !hook.is_null() {
            UnhookWindowsHookEx(hook);
        }
        result
    }
}

unsafe extern "system" fn on_change(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HCBT_SETFOCUS as i32 {
        let mut frames = [std::ptr::null_mut(); 48];
        // SAFETY: Writes at most the length of `frames`.
        let count = unsafe {
            RtlCaptureStackBackTrace(
                1,
                frames.len() as u32,
                frames.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        };
        let mut names: Vec<String> = Vec::new();
        for frame in &frames[..usize::from(count)] {
            let name = module(*frame);
            if names.last() != Some(&name) {
                names.push(name);
            }
        }
        eprintln!(
            "arcforge: focus to {wparam:#x} from {lparam:#x}: {}",
            names.join(" < ")
        );
    }
    // SAFETY: The arguments that Windows passed.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

fn module(address: *mut c_void) -> String {
    let mut module: HMODULE = std::ptr::null_mut();
    let mut path = [0_u16; 260];
    // SAFETY: Looks an address up; both buffers live here.
    let length = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            address.cast(),
            &raw mut module,
        );
        GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32)
    };
    let path = String::from_utf16_lossy(&path[..length as usize]);
    path.rsplit('\\').next().unwrap_or_default().to_owned()
}
