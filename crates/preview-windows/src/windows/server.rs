//! The class factory and the counts behind `DllCanUnloadNow`.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_api::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_POINTER};
use windows_api::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows_api::core::{BOOL, GUID, HRESULT, IUnknown, Interface, Ref, implement};

use super::CLSID_PREVIEW;
use super::handler::PreviewHandler;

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

/// Not agile either, so COM creates each handler in the apartment that
/// asked for the factory.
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
            if object.is_null() {
                return Err(E_POINTER.into());
            }
            // SAFETY: COM passes a writable out pointer, checked above.
            unsafe { object.write(std::ptr::null_mut()) };
            if !outer.is_null() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            let handler: IUnknown = PreviewHandler::new().into();
            // SAFETY: `interface` is the caller's interface ID and `object`
            // its out pointer; QueryInterface adds the reference it returns.
            unsafe { handler.query(interface, object) }.ok()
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
    if unsafe { *class } != CLSID_PREVIEW {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory { _live: Live::new() }.into();
    // SAFETY: As in CreateInstance: the caller's interface ID and out
    // pointer, which QueryInterface fills with a new reference.
    unsafe { factory.query(interface, object) }
}

#[cfg(test)]
mod tests {
    use windows_api::Win32::System::Com::IClassFactory;
    use windows_api::core::{GUID, IUnknown, Interface};

    use super::super::CLSID_PREVIEW;
    use super::{PreviewHandler, class_object};

    /// `IMarshal` and `IAgileObject`, which would let COM call an object on
    /// any thread.
    const FREE_THREADED: [GUID; 2] = [
        GUID::from_u128(0x00000003_0000_0000_c000_000000000046),
        GUID::from_u128(0x94ea2b94_e9cc_49e0_c0ff_ee64ca8f5b90),
    ];

    fn answers(object: &IUnknown, interface: &GUID) -> bool {
        let mut found = std::ptr::null_mut();
        // SAFETY: A live object, an interface ID and a writable out
        // pointer; a returned reference is released at once.
        let result = unsafe { object.query(interface, &mut found) };
        if result.is_ok() && !found.is_null() {
            // SAFETY: QueryInterface returned one reference to `found`.
            drop(unsafe { IUnknown::from_raw(found) });
            return true;
        }
        false
    }

    #[test]
    fn the_handler_and_its_factory_stay_in_their_apartment() {
        let handler: IUnknown = PreviewHandler::new().into();
        let mut factory = std::ptr::null_mut();
        // SAFETY: Our class ID, an interface ID and a writable out pointer.
        unsafe { class_object(&CLSID_PREVIEW, &IClassFactory::IID, &mut factory) }
            .ok()
            .expect("the class factory");
        // SAFETY: class_object returned one reference to the factory.
        let factory = unsafe { IUnknown::from_raw(factory) };
        for interface in &FREE_THREADED {
            assert!(!answers(&handler, interface), "handler {interface:?}");
            assert!(!answers(&factory, interface), "factory {interface:?}");
        }
    }
}
