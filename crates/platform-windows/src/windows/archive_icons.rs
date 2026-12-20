//! Change only this per-user installation's existing DefaultIcon values.
//! The program does not own the extension keys or the user's default apps.

use super::{shell_parsing_path, wide};
use crate::archive_icons::{self, Registration, Style, UserClasses};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey,
    RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};

static LOCK: Mutex<()> = Mutex::new(());
const READ_ERROR: &str = "Could not read the installed archive icons.";
const WRITE_ERROR: &str = "Could not update the icons. Reopen Settings to try again.";
const CHANGED: &str = "The installation changed. Reopen Settings to check the icons.";

pub(crate) fn archive_icons(choice: Option<Style>) -> Result<Option<Style>, String> {
    // A worker can outlive a closed Settings window. A newly opened one
    // must not read a partly updated set from that worker.
    let _guard = LOCK.lock().map_err(|_| WRITE_ERROR)?;
    let path = shell_parsing_path(std::env::current_exe().map_err(|_| READ_ERROR)?);
    let exe = path.to_str().ok_or(READ_ERROR)?;
    archive_icons::update(&mut CurrentUser, exe, choice)
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: this is the one handle returned on successful open.
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

impl Key {
    fn open(class: &str, subkey: &str, writable: bool) -> Result<Option<Self>, String> {
        let path = wide(&format!(r"Software\Classes\{class}\{subkey}"));
        let access = KEY_QUERY_VALUE | if writable { KEY_SET_VALUE } else { 0 };
        let mut key = null_mut();
        // SAFETY: path is terminated UTF-16. The output handle only
        // becomes owned on success. Never create a missing key.
        match unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, access, &mut key) } {
            ERROR_SUCCESS => Ok(Some(Self(key))),
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
            _ => Err(if writable { WRITE_ERROR } else { READ_ERROR }.into()),
        }
    }

    fn value(&self) -> Result<String, String> {
        // Bound both values even if a different installer has taken over.
        let mut data = vec![0u16; 32768];
        let mut bytes = std::mem::size_of_val(data.as_slice()) as u32;
        // SAFETY: live query handle, null names select the key's default
        // value. RegGetValueW takes the output size in bytes.
        let status = unsafe {
            RegGetValueW(
                self.0,
                null(),
                null(),
                RRF_RT_REG_SZ,
                null_mut(),
                data.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if status != ERROR_SUCCESS || !bytes.is_multiple_of(2) {
            return Err(READ_ERROR.into());
        }
        let value = data
            .get(..bytes as usize / 2)
            .and_then(|s| s.strip_suffix(&[0]))
            .ok_or(READ_ERROR)?;
        String::from_utf16(value).map_err(|_| READ_ERROR.into())
    }
}

struct CurrentUser;

impl UserClasses for CurrentUser {
    fn read(&self, class: &str) -> Result<Option<Registration>, String> {
        let Some(command) = Key::open(class, r"shell\open\command", false)? else {
            return Ok(None);
        };
        let icon = Key::open(class, "DefaultIcon", false)?.ok_or(READ_ERROR)?;
        Ok(Some(Registration {
            command: command.value()?,
            icon: icon.value()?,
        }))
    }

    fn replace(&mut self, class: &str, before: &Registration, icon: &str) -> Result<(), String> {
        let key = Key::open(class, "DefaultIcon", true)?.ok_or(CHANGED)?;
        let command = Key::open(class, r"shell\open\command", false)?.ok_or(CHANGED)?;
        if command.value()? != before.command || key.value()? != before.icon {
            return Err(CHANGED.into());
        }
        let data = wide(icon);
        let bytes =
            u32::try_from(std::mem::size_of_val(data.as_slice())).map_err(|_| WRITE_ERROR)?;
        // SAFETY: key has SET_VALUE access; a null name selects only
        // DefaultIcon's unnamed value. The byte count includes the NUL.
        let status =
            unsafe { RegSetValueExW(key.0, null(), 0, REG_SZ, data.as_ptr().cast(), bytes) };
        if status != ERROR_SUCCESS {
            return Err(WRITE_ERROR.into());
        }
        Ok(())
    }

    fn notify(&self) {
        // SAFETY: this shell event requires two null parameters.
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null(), null());
        }
    }
}
