//! Find the Windows App SDK runtime.
//!
//! A program can bring the runtime's libraries beside itself and name their
//! classes in its manifest. Otherwise Windows 11 adds an installed runtime
//! package to the running program (dynamic dependencies).

use std::ffi::c_void;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{ERROR_PROC_NOT_FOUND, S_OK};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapFree};
use windows_sys::core::{HRESULT, PCWSTR, PWSTR};

use super::super::wide;

/// The package family of the stable 2.x runtime.
const FAMILY: &str = "Microsoft.WindowsAppRuntime.2_8wekyb3d8bbwe";
/// 2.7.2.0, the version of the bindings.
const VERSION: u64 = 2 << 48 | 7 << 32 | 2 << 16;

/// `PackageDependencyProcessorArchitectures` in appmodel.h.
const ARCHITECTURE: i32 = if cfg!(target_arch = "aarch64") {
    0x10
} else {
    0x4
};

type TryCreate = unsafe extern "system" fn(
    user: *mut c_void,
    family: PCWSTR,
    version: u64,
    architectures: i32,
    lifetime: i32,
    artifact: PCWSTR,
    options: i32,
    identifier: *mut PWSTR,
) -> HRESULT;
type Add = unsafe extern "system" fn(
    identifier: PCWSTR,
    rank: i32,
    options: i32,
    context: *mut *mut c_void,
    full_name: *mut PWSTR,
) -> HRESULT;

pub(super) fn find() -> Result<(), String> {
    if beside_program() {
        // A partial copy can leave the activation DLL in place but omit
        // controls or resource indexes. Catch it before entering XAML.
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        for file in [
            "Microsoft.UI.Xaml.Controls.dll",
            "Microsoft.UI.Xaml.Controls.pri",
            "resources.pri",
        ] {
            if !program.with_file_name(file).is_file() {
                return Err(format!("missing {file} beside the program"));
            }
        }
        eprintln!("arcforge: WinUI comes from the folder of the program");
        return Ok(());
    }
    add_package().map_err(|code| {
        format!("the Windows App Runtime 2 is not installed or cannot be used ({code:#010x})")
    })?;
    eprintln!("arcforge: WinUI comes from the installed Windows App Runtime");
    Ok(())
}

pub(super) fn beside_program() -> bool {
    std::env::current_exe()
        .is_ok_and(|program| program.with_file_name("Microsoft.ui.xaml.dll").is_file())
}

fn add_package() -> Result<(), HRESULT> {
    let missing = (0x8007_0000 | ERROR_PROC_NOT_FOUND) as HRESULT;
    let library = wide("kernelbase.dll");
    // SAFETY: kernelbase.dll is loaded in every process. The functions exist
    // from Windows 11 on, so they are looked up by name; appmodel.h declares
    // them with these signatures.
    let (create, add) = unsafe {
        let library = GetModuleHandleW(library.as_ptr());
        let create = GetProcAddress(library, c"TryCreatePackageDependency".as_ptr().cast());
        let add = GetProcAddress(library, c"AddPackageDependency".as_ptr().cast());
        let (Some(create), Some(add)) = (create, add) else {
            return Err(missing);
        };
        (
            std::mem::transmute::<unsafe extern "system" fn() -> isize, TryCreate>(create),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Add>(add),
        )
    };
    let family = wide(FAMILY);
    let mut identifier: PWSTR = null_mut();
    // SAFETY: The family name outlives the call. Lifetime 0 ends the
    // dependency with this process, and no artifact is named. The strings
    // that the functions return come from the process heap.
    unsafe {
        let result = create(
            null_mut(),
            family.as_ptr(),
            VERSION,
            ARCHITECTURE,
            0,
            std::ptr::null(),
            0,
            &raw mut identifier,
        );
        if result != S_OK {
            return Err(result);
        }
        let mut context = null_mut();
        let mut full_name: PWSTR = null_mut();
        let result = add(identifier, 0, 0, &raw mut context, &raw mut full_name);
        HeapFree(GetProcessHeap(), 0, identifier.cast());
        if result != S_OK {
            return Err(result);
        }
        HeapFree(GetProcessHeap(), 0, full_name.cast());
    }
    Ok(())
}
