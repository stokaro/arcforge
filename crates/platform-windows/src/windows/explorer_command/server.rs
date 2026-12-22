//! The class factory and the counts behind `DllCanUnloadNow`.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_api::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_POINTER};
use windows_api::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows_api::core::{BOOL, GUID, HRESULT, IUnknown, Interface, Ref, implement};

use super::{CLSID, FolderCommand};

static OBJECTS: AtomicUsize = AtomicUsize::new(0);
static LOCKS: AtomicUsize = AtomicUsize::new(0);

/// One live COM object of this DLL, counted while it exists.
pub(super) struct Live(());

impl Live {
    pub(super) fn new() -> Self {
        OBJECTS.fetch_add(1, Ordering::SeqCst);
        Self(())
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(super) fn can_unload() -> bool {
    OBJECTS.load(Ordering::SeqCst) == 0 && LOCKS.load(Ordering::SeqCst) == 0
}

/// Keep the command in the shell surrogate's apartment.
#[implement(IClassFactory, Agile = false)]
struct Factory {
    _live: Live,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        interface: *const GUID,
        object: *mut *mut c_void,
    ) -> windows_core::Result<()> {
        super::guard(|| {
            if object.is_null() || interface.is_null() {
                return Err(E_POINTER.into());
            }
            // SAFETY: COM passes a writable out pointer, checked above.
            unsafe { object.write(std::ptr::null_mut()) };
            if !outer.is_null() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            let command: IUnknown = FolderCommand { _live: Live::new() }.into();
            // SAFETY: `interface` is the caller's interface ID and `object`
            // its out pointer; QueryInterface adds the reference it returns.
            unsafe { command.query(interface, object) }.ok()
        })
    }

    fn LockServer(&self, lock: BOOL) -> windows_core::Result<()> {
        if lock.as_bool() {
            LOCKS.fetch_add(1, Ordering::SeqCst);
        } else {
            let _ = LOCKS.try_update(Ordering::SeqCst, Ordering::SeqCst, |locks| {
                locks.checked_sub(1)
            });
        }
        Ok(())
    }
}

/// The class factory for `class`, as `interface`.
///
/// # Safety
/// The pointers are COM's: a class ID, an interface ID and a writable out
/// pointer, any of which may be null.
pub(super) unsafe fn class_object(
    class: *const GUID,
    interface: *const GUID,
    object: *mut *mut c_void,
) -> HRESULT {
    if object.is_null() || class.is_null() || interface.is_null() {
        return E_POINTER;
    }
    // SAFETY: Checked non-null above; COM's out pointer is writable.
    unsafe { object.write(std::ptr::null_mut()) };
    // SAFETY: Checked non-null above; COM passes a GUID.
    if unsafe { *class } != CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory { _live: Live::new() }.into();
    // SAFETY: As in CreateInstance: the caller's interface ID and out
    // pointer, which QueryInterface fills with a new reference.
    unsafe { factory.query(interface, object) }
}
