//! The page of Windows' Settings that changes default apps. Only the user
//! can change them, there or in Open with.

use std::ptr::{null, null_mut};

use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_ANY, RRF_RT_REG_SZ,
    RegGetValueW,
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

fn class_value_present(key: &str, value: Option<&str>, format: u32) -> bool {
    registry_value_present(HKEY_CLASSES_ROOT, key, value, format)
}

fn registry_value_present(root: HKEY, key: &str, value: Option<&str>, format: u32) -> bool {
    let key = wide(key);
    let value = value.map(wide);
    // SAFETY: Names are NUL-terminated and no data is requested. HKEY_CLASSES_ROOT
    // is the current user's merged view of the Explorer registrations.
    unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            value.as_ref().map_or_else(null, |name| name.as_ptr()),
            format,
            null_mut(),
            null_mut(),
            null_mut(),
        ) == 0
    }
}

fn action_state(key: &str) -> ShellAction {
    if ["LegacyDisable", "ProgrammaticAccessOnly"]
        .into_iter()
        .any(|value| class_value_present(key, Some(value), RRF_RT_ANY))
    {
        ShellAction::Hidden
    } else if class_value_present(&format!(r"{key}\command"), None, RRF_RT_REG_SZ) {
        ShellAction::Registered
    } else {
        ShellAction::Missing
    }
}

#[derive(Clone, Copy)]
enum ShellAction {
    Registered,
    Hidden,
    Missing,
}

pub(crate) fn desktop_setup() -> Vec<&'static str> {
    let zip = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .any(|root| {
            is_registered(root, "ArcForge")
                && registry_value_present(
                    root,
                    r"Software\Stokaro\ArcForge\Capabilities\FileAssociations",
                    Some(".zip"),
                    RRF_RT_REG_SZ,
                )
        })
        && class_value_present(r"ArcForge.zip\shell\open\command", None, RRF_RT_REG_SZ);
    let compress = action_state(r"AllFilesystemObjects\shell\ArcForge.Compress");
    let extract = action_state(r"SystemFileAssociations\.zip\shell\ArcForge.Extract");
    let test = action_state(r"SystemFileAssociations\.zip\shell\ArcForge.Test");
    use ShellAction::{Hidden, Missing, Registered};
    vec![
        if zip {
            "ZIP Open With is registered for ArcForge."
        } else {
            "ZIP Open With is missing. Install or repair the ArcForge MSI."
        },
        match compress {
            Registered => {
                "Explorer Compress is registered. On Windows 11, check Show more options."
            }
            Hidden => {
                "Explorer Compress is disabled. Check shell settings or repair the ArcForge MSI."
            }
            Missing => "Explorer Compress is missing. Install or repair the ArcForge MSI.",
        },
        match extract {
            Registered => {
                "Explorer Extract is registered for ZIP. On Windows 11, check Show more options."
            }
            Hidden => {
                "Explorer Extract is disabled for ZIP. Check shell settings or repair the ArcForge MSI."
            }
            Missing => "Explorer Extract is missing for ZIP. Install or repair the ArcForge MSI.",
        },
        match test {
            Registered => {
                "Explorer Test is registered for ZIP. On Windows 11, check Show more options."
            }
            Hidden => {
                "Explorer Test is disabled for ZIP. Check shell settings or repair the ArcForge MSI."
            }
            Missing => "Explorer Test is missing for ZIP. Install or repair the ArcForge MSI.",
        },
    ]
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
