//! Windows 11's optional Explorer command. The registered COM surrogate
//! passes one shell selection. It never loads an archive provider. Only
//! the explicit DLL target exports this class, separate from the desktop.

mod server;

use std::ffi::{OsStr, OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::Command;

use windows_api::Win32::Foundation::{
    E_FAIL, E_INVALIDARG, E_NOTIMPL, E_UNEXPECTED, HMODULE, S_FALSE, S_OK,
};
use windows_api::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows_api::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};
use windows_api::Win32::UI::Shell::{
    ECF_DEFAULT, ECS_ENABLED, ECS_HIDDEN, IEnumExplorerCommand, IExplorerCommand,
    IExplorerCommand_Impl, IShellItemArray, SHStrDupW, SIGDN_FILESYSPATH,
};
use windows_api::core::{BOOL, GUID, HRESULT, PCWSTR, PWSTR, Ref, implement, w};

const CLSID: GUID = GUID::from_u128(0x65a49a27_c5fb_4743_94ae_a462345d876f);

fn desktop() -> windows_core::Result<PathBuf> {
    static ANCHOR: u8 = 0;
    let mut module = HMODULE::default();
    let mut path = vec![0u16; 32_768];
    // SAFETY: FROM_ADDRESS takes a static address inside this loaded
    // DLL. Its reference count is unchanged. The output is owned here.
    let length = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(std::ptr::addr_of!(ANCHOR).cast()),
            &mut module,
        )?;
        GetModuleFileNameW(Some(module), &mut path) as usize
    };
    if length == 0 || length >= path.len() {
        return Err(E_FAIL.into());
    }
    let file = PathBuf::from(OsString::from_wide(&path[..length]));
    if !file.is_absolute() {
        return Err(E_FAIL.into());
    }
    Ok(file.with_file_name("arcforge.exe"))
}

fn supported(path: &Path) -> bool {
    path.is_absolute()
        && matches!(path.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::UNC(_, _)))
        && path.extension().is_some_and(|ext| {
            ["zip", "7z", "tar"]
                .iter()
                .any(|name| ext.eq_ignore_ascii_case(OsStr::new(name)))
        })
}

fn invocation(binary: &Path, path: &Path) -> windows_core::Result<Command> {
    if !supported(path) || !binary.is_absolute() {
        return Err(E_INVALIDARG.into());
    }
    let mut command = Command::new(binary);
    command.args(["--open-as-folder", "--"]).arg(path);
    Ok(command)
}

fn selection(items: Ref<IShellItemArray>) -> windows_core::Result<PathBuf> {
    let items = items.ok()?;
    // SAFETY: The caller lends a live array. Only query item zero for
    // single selection. Copy the absolute file system path before freeing
    // the shell allocation, preserving UTF-16 including unpaired units.
    unsafe {
        if items.GetCount()? != 1 {
            return Err(E_INVALIDARG.into());
        }
        let name = items.GetItemAt(0)?.GetDisplayName(SIGDN_FILESYSPATH)?;
        if name.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let path = PathBuf::from(OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0.cast()));
        Ok(path)
    }
}

#[implement(IExplorerCommand, Agile = false)]
struct FolderCommand {
    _live: server::Live,
}

impl IExplorerCommand_Impl for FolderCommand_Impl {
    fn GetTitle(&self, _: Ref<IShellItemArray>) -> windows_core::Result<PWSTR> {
        // SAFETY: SHStrDupW copies the terminated label into COM-owned memory.
        unsafe { SHStrDupW(w!("Open as folder with ArcForge")) }
    }

    fn GetToolTip(&self, _: Ref<IShellItemArray>) -> windows_core::Result<PWSTR> {
        // SAFETY: The shell frees this copy as it does the title.
        unsafe { SHStrDupW(w!("Browse this archive as a read-only folder")) }
    }

    fn GetIcon(&self, _: Ref<IShellItemArray>) -> windows_core::Result<PWSTR> {
        guard(|| {
            let mut path = desktop()?.into_os_string();
            path.push(",0");
            let wide: Vec<_> = path.encode_wide().chain([0]).collect();
            // SAFETY: The input remains live while the shell makes a copy.
            unsafe { SHStrDupW(PCWSTR(wide.as_ptr())) }
        })
    }

    fn GetCanonicalName(&self) -> windows_core::Result<GUID> {
        Ok(CLSID)
    }

    fn GetState(&self, items: Ref<IShellItemArray>, _: BOOL) -> windows_core::Result<u32> {
        guard(|| {
            Ok(if selection(items).is_ok_and(|path| supported(&path)) {
                ECS_ENABLED
            } else {
                ECS_HIDDEN
            }
            .0 as u32)
        })
    }

    fn Invoke(&self, items: Ref<IShellItemArray>, _: Ref<IBindCtx>) -> windows_core::Result<()> {
        guard(|| {
            let path = selection(items)?;
            invocation(&desktop()?, &path)?
                .spawn()
                .map_err(|_| windows_core::Error::from(E_FAIL))?;
            Ok(())
        })
    }

    fn GetFlags(&self) -> windows_core::Result<u32> {
        Ok(ECF_DEFAULT.0 as u32)
    }

    fn EnumSubCommands(&self) -> windows_core::Result<IEnumExplorerCommand> {
        Err(E_NOTIMPL.into())
    }
}

/// Contain panics inside the DLL boundary.
fn guard<T>(body: impl FnOnce() -> windows_core::Result<T>) -> windows_core::Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(body))
        .unwrap_or_else(|_| Err(E_UNEXPECTED.into()))
}

/// COM asks for the command's class factory.
///
/// # Safety
/// COM passes a valid class ID and interface ID and a writable out pointer.
#[cfg_attr(arcforge_explorer_dll, unsafe(export_name = "DllGetClassObject"))]
pub unsafe extern "system" fn dll_get_class_object(
    class: *const GUID,
    interface: *const GUID,
    object: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: The caller's pointers are passed on as COM passed them.
    guard(|| unsafe { server::class_object(class, interface, object) }.ok())
        .map_or_else(|error| error.code(), |()| S_OK)
}
#[cfg_attr(arcforge_explorer_dll, unsafe(export_name = "DllCanUnloadNow"))]
pub extern "system" fn dll_can_unload_now() -> HRESULT {
    if server::can_unload() { S_OK } else { S_FALSE }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use windows_api::Win32::Foundation::CLASS_E_CLASSNOTAVAILABLE;
    use windows_api::Win32::System::Com::IClassFactory;
    use windows_api::core::Interface;

    #[test]
    fn one_supported_archive_becomes_one_literal_argument() {
        let path = Path::new(r"C:\My files\-draft & preview 你好.ZIP");
        let binary = Path::new(r"C:\Program Files\ArcForge\arcforge.exe");
        let call = invocation(binary, path).unwrap();
        assert_eq!(call.get_program(), binary);
        assert_eq!(
            call.get_args().collect::<Vec<_>>(),
            ["--open-as-folder", "--", path.to_str().unwrap()]
        );
        for bad in [
            r"C:\A\file.txt",
            r"..\note.zip",
            r"C:\b\run.zip.exe",
            r"\\.\pipe\bad.zip",
        ] {
            assert!(invocation(binary, Path::new(bad)).is_err(), "{bad}");
        }
        for ext in ["tar", "zip", "7Z"] {
            assert!(invocation(binary, &path.with_extension(ext)).is_ok());
        }
    }

    #[test]
    fn activate_only_our_command_and_hide_an_empty_selection() {
        let mut object = std::ptr::null_mut();
        // SAFETY: All input GUIDs and the out pointer are live. No COM
        // apartment is needed for this direct in-process factory call.
        unsafe {
            assert_eq!(
                dll_get_class_object(&GUID::zeroed(), &IClassFactory::IID, &mut object),
                CLASS_E_CLASSNOTAVAILABLE
            );
            assert!(object.is_null());
            dll_get_class_object(&CLSID, &IClassFactory::IID, &mut object)
                .ok()
                .unwrap();
            let factory = IClassFactory::from_raw(object);
            assert_eq!(dll_can_unload_now(), S_FALSE);
            let command: IExplorerCommand = factory.CreateInstance(None).unwrap();
            assert_eq!(command.GetCanonicalName().unwrap(), CLSID);
            assert_eq!(command.GetState(None, false).unwrap(), ECS_HIDDEN.0 as u32);
            assert!(command.Invoke(None, None).is_err());
            let title = command.GetTitle(None).unwrap();
            assert_eq!(title.to_string().unwrap(), "Open as folder with ArcForge");
            CoTaskMemFree(Some(title.0.cast()));
        }
    }
}
