//! The page of Windows' Settings that changes default apps. Only the user
//! can change them, there or in Open with.

use std::ptr::{null, null_mut};

use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::wide;

/// Whether `name` is a registered application under `root`, as ArcForge's
/// installer registers it for one user or for all of them.
fn is_registered(root: HKEY, name: &str) -> bool {
    let key = wide("Software\\RegisteredApplications");
    let name = wide(name);
    // SAFETY: Both strings are NUL-terminated and outlive the call. Without
    // a buffer it only reports whether the string value exists.
    let result = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            null_mut(),
        )
    };
    result == 0
}

/// The page of `application` where Windows knows it, or the list of all
/// applications. A Windows that does not know the parameter shows the list.
fn page(application: &str, user: bool, machine: bool) -> String {
    let scope = match (user, machine) {
        (true, _) => "?registeredAppUser=",
        (_, true) => "?registeredAppMachine=",
        _ => return "ms-settings:defaultapps".into(),
    };
    format!("ms-settings:defaultapps{scope}{application}")
}

pub(crate) fn open_default_apps(application: &str) -> Result<(), String> {
    let page = wide(&page(
        application,
        is_registered(HKEY_CURRENT_USER, application),
        is_registered(HKEY_LOCAL_MACHINE, application),
    ));
    let verb = wide("open");
    // SAFETY: The strings are NUL-terminated and outlive the call, which
    // needs no owner window, parameters or folder.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            page.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    } as usize;
    // Values up to 32 are errors.
    if result > 32 {
        Ok(())
    } else {
        Err(format!("Windows could not open its Settings ({result})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_names_the_application_where_windows_knows_it() {
        for (user, machine, expected) in [
            (
                true,
                false,
                "ms-settings:defaultapps?registeredAppUser=ArcForge",
            ),
            (
                false,
                true,
                "ms-settings:defaultapps?registeredAppMachine=ArcForge",
            ),
            (
                true,
                true,
                "ms-settings:defaultapps?registeredAppUser=ArcForge",
            ),
            (false, false, "ms-settings:defaultapps"),
        ] {
            assert_eq!(page("ArcForge", user, machine), expected);
        }
        assert!(!is_registered(HKEY_CURRENT_USER, "no such application"));
    }
}
