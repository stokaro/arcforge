//! Apply and remove the per-user registration in
//! [`crate::registration`].
//!
//! Registration first checks that no other handler holds the `.zip`
//! association in the user's hive and writes nothing if one does. Removal
//! deletes the association only while it still names ArcForge's class, then
//! the handler list value and the class key, and it succeeds when there is
//! nothing left to remove, so both directions can run any number of times.

use windows_api::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR,
};
use windows_api::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegDeleteKeyW, RegDeleteTreeW, RegGetValueW,
    RegOpenKeyExW, RegQueryInfoKeyW, RegSetValueExW,
};
use windows_api::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows_api::core::{HRESULT, PCWSTR};

use crate::CLSID;
pub(super) use crate::registration::USER;
use crate::registration::{EXTENSIONS, Roots, names_handler};

use super::shell::wide;

fn check(status: WIN32_ERROR) -> windows_core::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(HRESULT::from_win32(status.0).into())
    }
}

/// `status`, with a missing key or value counted as done.
fn gone(status: WIN32_ERROR) -> windows_core::Result<()> {
    if status == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        check(status)
    }
}

/// An open key, closed on drop.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: A key this module opened or created.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn create(path: &str) -> windows_core::Result<Key> {
    let path = wide(path);
    let mut key = HKEY::default();
    // SAFETY: A NUL-terminated path and a writable out handle, closed by
    // Key.
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
    };
    check(status)?;
    Ok(Key(key))
}

fn set(key: &Key, name: Option<&str>, data: &str) -> windows_core::Result<()> {
    let name = name.map(wide);
    let data = wide(data);
    // REG_SZ data is the UTF-16 bytes with the terminating NUL.
    let bytes: Vec<u8> = data.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    // SAFETY: An open key, an optional NUL-terminated name, and the bytes.
    let status = unsafe {
        RegSetValueExW(
            key.0,
            name.as_ref()
                .map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr())),
            None,
            REG_SZ,
            Some(&bytes),
        )
    };
    check(status)
}

/// The string at `path`'s value `name`, the default value when None.
fn read(path: &str, name: Option<&str>) -> windows_core::Result<Option<String>> {
    let path = wide(path);
    let name = name.map(wide);
    let name = name
        .as_ref()
        .map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));
    let mut size = 0_u32;
    // SAFETY: Ask for the size: no buffer, a writable size.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            name,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    check(status)?;
    let mut buffer = vec![0_u16; (size as usize).div_ceil(2).max(1)];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: The buffer is writable for `size` bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            name,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    check(status)?;
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    Ok(Some(String::from_utf16_lossy(&buffer[..end])))
}

/// Delete `path` if it has no subkeys and no values.
fn prune(path: &str) -> windows_core::Result<()> {
    let wide_path = wide(path);
    let mut key = HKEY::default();
    // SAFETY: A NUL-terminated path and a writable out handle.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide_path.as_ptr()),
            None,
            KEY_READ,
            &mut key,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check(status)?;
    let key = Key(key);
    let (mut subkeys, mut values) = (0_u32, 0_u32);
    // SAFETY: An open key and two writable counts; the rest is not asked.
    let status = unsafe {
        RegQueryInfoKeyW(
            key.0,
            None,
            None,
            None,
            Some(&mut subkeys),
            None,
            None,
            Some(&mut values),
            None,
            None,
            None,
            None,
        )
    };
    drop(key);
    check(status)?;
    if subkeys == 0 && values == 0 {
        // SAFETY: A NUL-terminated path of an empty key.
        gone(unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(wide_path.as_ptr())) })?;
    }
    Ok(())
}

fn notify() {
    // SAFETY: SHCNE_ASSOCCHANGED takes no items.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// Register the DLL at `dll` for the current user under `roots`.
pub(super) fn register(roots: &Roots<'_>, dll: &str) -> windows_core::Result<()> {
    for extension in EXTENSIONS {
        if let Some(current) = read(&roots.association_key(extension), None)?
            && !current.trim().is_empty()
            && !names_handler(&current)
        {
            // Another handler holds the association; leave it alone.
            return Err(HRESULT::from_win32(ERROR_ALREADY_EXISTS.0).into());
        }
    }
    let written = roots.values(dll).iter().try_for_each(|value| {
        let key = create(&value.key)?;
        set(&key, value.name, &value.data)
    });
    if let Err(error) = written {
        let _ = unregister(roots);
        return Err(error);
    }
    if roots.classes == USER.classes {
        notify();
    }
    Ok(())
}

/// Remove the current user's registration under `roots`: only what still
/// names ArcForge's class.
pub(super) fn unregister(roots: &Roots<'_>) -> windows_core::Result<()> {
    for extension in EXTENSIONS {
        let association = roots.association_key(extension);
        if read(&association, None)?.is_some_and(|current| names_handler(&current)) {
            let path = wide(&association);
            // SAFETY: A NUL-terminated path of the association key.
            gone(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr())) })?;
            // SAFETY: As above; RegDeleteTreeW empties, this removes.
            gone(unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr())) })?;
            for parent in roots.association_parents(extension) {
                prune(&parent)?;
            }
        }
    }
    let handlers = wide(roots.handlers);
    let name = wide(CLSID);
    // SAFETY: NUL-terminated key path and value name.
    gone(unsafe {
        RegDeleteKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(handlers.as_ptr()),
            PCWSTR(name.as_ptr()),
        )
    })?;
    let class = wide(&roots.class_key());
    // SAFETY: A NUL-terminated path of ArcForge's own class key.
    gone(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(class.as_ptr())) })?;
    // SAFETY: As above.
    gone(unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(class.as_ptr())) })?;
    if roots.classes == USER.classes {
        notify();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A private tree under the user's hive, removed when the test ends.
    struct Scratch {
        base: String,
        classes: String,
        handlers: String,
    }

    impl Scratch {
        fn new(name: &str) -> Self {
            let base = format!(r"Software\ArcForgeTest-{}-{name}", std::process::id());
            Self {
                classes: format!(r"{base}\Classes"),
                handlers: format!(r"{base}\Handlers"),
                base,
            }
        }

        fn roots(&self) -> Roots<'_> {
            Roots {
                classes: &self.classes,
                handlers: &self.handlers,
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let base = wide(&self.base);
            // SAFETY: The test's own key path.
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(base.as_ptr()));
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(base.as_ptr()));
            }
        }
    }

    fn exists(path: &str) -> bool {
        let path = wide(path);
        let mut key = HKEY::default();
        // SAFETY: A NUL-terminated path and a writable out handle.
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                None,
                KEY_READ,
                &mut key,
            )
        };
        if status == ERROR_SUCCESS {
            drop(Key(key));
        }
        status == ERROR_SUCCESS
    }

    #[test]
    fn registration_writes_every_value_and_runs_twice() {
        let scratch = Scratch::new("write");
        let roots = scratch.roots();
        register(&roots, r"C:\ArcForge\arcforge_preview.dll").unwrap();
        register(&roots, r"C:\ArcForge\arcforge_preview.dll").unwrap();
        for value in roots.values(r"C:\ArcForge\arcforge_preview.dll") {
            assert_eq!(
                read(&value.key, value.name).unwrap().as_deref(),
                Some(value.data.as_str()),
                "{value:?}"
            );
        }
        unregister(&roots).unwrap();
        unregister(&roots).unwrap();
        assert!(!exists(&roots.class_key()));
        assert!(!exists(&format!(
            r"{}\SystemFileAssociations",
            roots.classes
        )));
        assert_eq!(read(roots.handlers, Some(CLSID)).unwrap(), None);
    }

    #[test]
    fn another_handler_keeps_its_association() {
        let scratch = Scratch::new("foreign");
        let roots = scratch.roots();
        let foreign = "{00000000-1111-2222-3333-444444444444}";
        let key = create(&roots.association_key(".zip")).unwrap();
        set(&key, None, foreign).unwrap();
        drop(key);
        let refused = register(&roots, r"C:\ArcForge\arcforge_preview.dll").unwrap_err();
        assert_eq!(refused.code(), HRESULT::from_win32(ERROR_ALREADY_EXISTS.0));
        // Nothing was written.
        assert!(!exists(&roots.class_key()));
        assert_eq!(read(roots.handlers, Some(CLSID)).unwrap(), None);
        // Removal leaves the foreign association as it was.
        unregister(&roots).unwrap();
        assert_eq!(
            read(&roots.association_key(".zip"), None)
                .unwrap()
                .as_deref(),
            Some(foreign)
        );
    }

    #[test]
    fn removal_keeps_unrelated_values_next_to_the_association() {
        let scratch = Scratch::new("neighbors");
        let roots = scratch.roots();
        register(&roots, r"C:\ArcForge\arcforge_preview.dll").unwrap();
        let [shellex, ..] = roots.association_parents(".zip");
        let other = format!(r"{shellex}\{{e357fccd-a995-4576-b01f-234630154e96}}");
        let key = create(&other).unwrap();
        set(&key, None, "{11111111-2222-3333-4444-555555555555}").unwrap();
        drop(key);
        unregister(&roots).unwrap();
        assert!(!exists(&roots.association_key(".zip")));
        assert!(exists(&other));
    }
}
