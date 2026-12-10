//! What the process can show and where it runs, for the startup failure
//! report (#59): whether its window station is the visible, interactive
//! one, and the processor Windows itself runs on.

use std::ffi::c_void;

use windows_sys::Win32::System::StationsAndDesktops::{
    GetProcessWindowStation, GetUserObjectInformationW, UOI_FLAGS, USEROBJECTFLAGS,
};
use windows_sys::Win32::System::SystemInformation::{
    IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_ARM64, IMAGE_FILE_MACHINE_UNKNOWN,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};
use windows_sys::Win32::UI::WindowsAndMessaging::WSF_VISIBLE;

/// The process's window station has a visible display, so the user can see
/// a dialog. A service or a task without a logon runs in an invisible one,
/// where a modal dialog would wait for ever.
pub(crate) fn window_station_is_visible() -> bool {
    // SAFETY: The handle belongs to the process and must not be closed; the
    // query writes at most the given size into the local structure.
    unsafe {
        let station = GetProcessWindowStation();
        if station.is_null() {
            return false;
        }
        let mut flags = USEROBJECTFLAGS::default();
        let mut needed = 0;
        GetUserObjectInformationW(
            station,
            UOI_FLAGS,
            std::ptr::from_mut(&mut flags).cast::<c_void>(),
            std::mem::size_of::<USEROBJECTFLAGS>() as u32,
            &mut needed,
        ) != 0
            && flags.dwFlags & WSF_VISIBLE as u32 != 0
    }
}

/// Windows runs on Arm, whether this build is native or emulated x64.
pub(crate) fn runs_on_arm() -> bool {
    let mut process: IMAGE_FILE_MACHINE = IMAGE_FILE_MACHINE_UNKNOWN;
    let mut native: IMAGE_FILE_MACHINE = IMAGE_FILE_MACHINE_UNKNOWN;
    // SAFETY: The pseudo handle of the current process needs no closing;
    // both out pointers refer to local integers.
    let known = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, &mut native) } != 0;
    if known {
        native == IMAGE_FILE_MACHINE_ARM64
    } else {
        cfg!(target_arch = "aarch64")
    }
}
