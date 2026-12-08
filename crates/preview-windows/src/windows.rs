//! The COM server that Explorer's preview host loads, and every unsafe call
//! of the crate.
//!
//! - `server`: the exported entry points' class factory and object counts.
//! - `handler`: the preview handler object and the host's lifecycle calls.
//! - `stream`: the worker that reads the host's `IStream` through the core.
//! - `temporary`: where the core copies a stream it reads only from a
//!   file, below `LocalAppData\Low`.
//! - `view`: the child window and its native controls.
//! - `shell`: the user's locale and the Shell's icons and type names.
//! - `theme`: colors, the outline's expand glyphs and the activation
//!   context for Common Controls 6.
//! - `register`: the per-user registration `regsvr32` writes and removes.
//!
//! Each unsafe block states what makes its call sound. Threads: the host
//! calls the handler and the window procedures on its single-threaded
//! apartment thread; only the worker in `stream` and the one cleanup pass in
//! `temporary` run elsewhere, and the worker talks back through a mailbox
//! and a posted message.

mod handler;
mod register;
mod server;
mod shell;
mod stream;
mod temporary;
mod theme;
mod view;

use std::ffi::c_void;
use std::sync::{Mutex, Once, PoisonError};

use windows_api::Win32::Foundation::{E_FAIL, E_UNEXPECTED, HMODULE, S_FALSE, S_OK};
use windows_api::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
};
use windows_api::core::{GUID, HRESULT, PCWSTR};

/// The handler's class ID; [`crate::CLSID`] is its string form.
pub(crate) const CLSID_PREVIEW: GUID = GUID::from_u128(0x204aa67f_c8c6_40db_b501_418ea1aa8498);

/// Any address inside this DLL, to find its module.
static ANCHOR: u8 = 0;

/// This DLL's module handle, without changing its reference count.
fn module() -> HMODULE {
    let mut module = HMODULE::default();
    // SAFETY: FROM_ADDRESS takes an address inside a loaded module, here a
    // static of this DLL, in place of a name; UNCHANGED_REFCOUNT leaves the
    // count alone, so nothing is to be released. `module` is a valid out
    // pointer.
    let found = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(std::ptr::addr_of!(ANCHOR).cast()),
            &mut module,
        )
    };
    if found.is_err() {
        return HMODULE::default();
    }
    module
}

/// Keep this DLL loaded until the host process exits.
///
/// A worker can still be inside the host's `IStream::Read` after `Unload`
/// released every COM object, and its code is this DLL's. If COM unloaded
/// the DLL then (`DllCanUnloadNow` would allow it), the worker would run
/// unmapped code and take the host down. Pinning costs nothing that
/// matters: the preview host exits when it has nothing left to show.
fn pin() {
    static PIN: Once = Once::new();
    PIN.call_once(|| {
        let mut module = HMODULE::default();
        // SAFETY: As in `module`; PIN makes the loader keep the module
        // until the process ends, with no handle to release.
        let _ = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
                PCWSTR(std::ptr::addr_of!(ANCHOR).cast()),
                &mut module,
            )
        };
    });
}

/// The full path of this DLL, for its registration.
fn module_path() -> Option<String> {
    let module = module();
    if module.is_invalid() {
        return None;
    }
    let mut buffer = vec![0_u16; 260];
    loop {
        // SAFETY: `module` is this loaded DLL and the buffer is writable
        // for its whole length.
        let length = unsafe { GetModuleFileNameW(Some(module), &mut buffer) } as usize;
        if length == 0 {
            return None;
        }
        if length < buffer.len() {
            return String::from_utf16(&buffer[..length]).ok();
        }
        if buffer.len() >= 32_768 {
            return None;
        }
        buffer.resize(buffer.len() * 2, 0);
    }
}

/// Where and why the last panic of this DLL happened.
static LAST_PANIC: Mutex<Option<String>> = Mutex::new(None);

/// Record each panic of this DLL instead of printing it: the preview host
/// has no console, and the view shows the last one when a panic stops it.
/// The hook belongs to this DLL's own Rust runtime, not to the host.
fn record_panics() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            *LAST_PANIC.lock().unwrap_or_else(PoisonError::into_inner) = Some(info.to_string());
        }));
    });
}

/// The last recorded panic, taken.
fn take_panic() -> Option<String> {
    LAST_PANIC
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
}

/// Run `body` and turn a panic into `E_UNEXPECTED`: an unwinding panic must
/// not cross into the host, which would end its process.
fn guard<T>(body: impl FnOnce() -> windows_core::Result<T>) -> windows_core::Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(body))
        .unwrap_or_else(|_| Err(E_UNEXPECTED.into()))
}

/// COM asks for the handler's class factory.
///
/// # Safety
/// COM passes a valid class ID and interface ID and a writable out pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    interface: *const GUID,
    object: *mut *mut c_void,
) -> HRESULT {
    record_panics();
    // SAFETY: The caller's pointers are passed on as COM passed them.
    guard(|| unsafe { server::class_object(class, interface, object) }.ok())
        .map_or_else(|error| error.code(), |()| S_OK)
}

/// COM asks whether the DLL may be unloaded: only with no live objects and
/// no server locks. Once a preview has started, `pin` keeps the DLL anyway.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if server::can_unload() { S_OK } else { S_FALSE }
}

/// `regsvr32` registers the handler for the current user.
#[unsafe(no_mangle)]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    guard(|| {
        let path = module_path().ok_or_else(|| windows_core::Error::from(E_FAIL))?;
        register::register(&register::USER, &path)
    })
    .map_or_else(|error| error.code(), |()| S_OK)
}

/// `regsvr32 /u` removes the current user's registration: only the keys
/// that still name this handler.
#[unsafe(no_mangle)]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    guard(|| register::unregister(&register::USER)).map_or_else(|error| error.code(), |()| S_OK)
}
