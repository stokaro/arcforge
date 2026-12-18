//! The CFPlugIn that Spotlight's `mdworker` loads: the only native FFI
//! boundary of the importer.
//!
//! The plug-in follows the contract of `MDImporter.h` in the CoreServices
//! Metadata framework. Its Info.plist names one factory,
//! [`MetadataImporterPluginFactory`], for the importer type
//! `8B08C4BF-415B-11D8-B3F9-0003936726FC`. The factory returns an instance
//! whose first field points at a COM-style function table: the three
//! `IUnknown` functions, then `ImporterImportData`. CoreFoundation keeps the
//! instance alive through `AddRef` and `Release`.
//!
//! Every function here is called by `mdworker` with pointers it owns; each
//! documents what it relies on. No Rust panic crosses the C boundary.

use std::ffi::{c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

type Boolean = u8;
type CFIndex = isize;
type CFTypeRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CFStringRef = *const c_void;
type CFUUIDRef = *const c_void;
type CFMutableDictionaryRef = *mut c_void;
type CFStringEncoding = u32;
type HResult = i32;

const K_CF_STRING_ENCODING_UTF8: CFStringEncoding = 0x0800_0100;
const S_OK: HResult = 0;
const E_NOINTERFACE: HResult = 0x8000_0004_u32 as i32;

/// The bytes of a UUID, which `QueryInterface` gets by value (`REFIID`).
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct CFUUIDBytes([u8; 16]);

/// `kMDImporterTypeID`.
const IMPORTER_TYPE: [u8; 16] = [
    0x8B, 0x08, 0xC4, 0xBF, 0x41, 0x5B, 0x11, 0xD8, 0xB3, 0xF9, 0x00, 0x03, 0x93, 0x67, 0x26, 0xFC,
];
/// `kMDImporterInterfaceID`, as the header's bytes give it.
const IMPORTER_INTERFACE: [u8; 16] = [
    0x6E, 0xBC, 0x27, 0xC4, 0x89, 0x9C, 0x11, 0xD8, 0x84, 0xAE, 0x00, 0x03, 0x93, 0x67, 0x26, 0xFC,
];
/// `IUnknownUUID`, 00000000-0000-0000-C000-000000000046.
const UNKNOWN_INTERFACE: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];
/// ArcForge's factory, `CFPlugInFactories` in the Info.plist. The xtask
/// packager writes the same value.
const FACTORY: [u8; 16] = [
    0x5E, 0x2C, 0x8A, 0x71, 0x3F, 0x4B, 0x4D, 0x9E, 0x9B, 0x61, 0x0C, 0x7A, 0x1D, 0x52, 0xE4, 0x83,
];

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFUUIDGetConstantUUIDWithBytes(
        allocator: CFAllocatorRef,
        b0: u8,
        b1: u8,
        b2: u8,
        b3: u8,
        b4: u8,
        b5: u8,
        b6: u8,
        b7: u8,
        b8: u8,
        b9: u8,
        b10: u8,
        b11: u8,
        b12: u8,
        b13: u8,
        b14: u8,
        b15: u8,
    ) -> CFUUIDRef;
    fn CFUUIDGetUUIDBytes(uuid: CFUUIDRef) -> CFUUIDBytes;
    fn CFPlugInAddInstanceForFactory(factory: CFUUIDRef);
    fn CFPlugInRemoveInstanceForFactory(factory: CFUUIDRef);
    fn CFStringGetLength(string: CFStringRef) -> CFIndex;
    fn CFStringGetMaximumSizeOfFileSystemRepresentation(string: CFStringRef) -> CFIndex;
    fn CFStringGetFileSystemRepresentation(
        string: CFStringRef,
        buffer: *mut c_char,
        size: CFIndex,
    ) -> Boolean;
    fn CFStringCreateWithBytes(
        allocator: CFAllocatorRef,
        bytes: *const u8,
        length: CFIndex,
        encoding: CFStringEncoding,
        external: Boolean,
    ) -> CFStringRef;
    fn CFDictionarySetValue(dictionary: CFMutableDictionaryRef, key: CFTypeRef, value: CFTypeRef);
    fn CFRelease(value: CFTypeRef);
}

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    /// The attribute Spotlight matches a plain search against.
    static kMDItemTextContent: CFStringRef;
}

/// `MDImporterInterfaceStruct`: `IUNKNOWN_C_GUTS`, then the import.
#[repr(C)]
struct Interface {
    reserved: *const c_void,
    query_interface: unsafe extern "C" fn(*mut c_void, CFUUIDBytes, *mut *mut c_void) -> HResult,
    add_ref: unsafe extern "C" fn(*mut c_void) -> u32,
    release: unsafe extern "C" fn(*mut c_void) -> u32,
    import: unsafe extern "C" fn(
        *mut c_void,
        CFMutableDictionaryRef,
        CFStringRef,
        CFStringRef,
    ) -> Boolean,
}

// SAFETY: The table holds only function pointers and a null pointer, and
// is never written.
unsafe impl Sync for Interface {}

static INTERFACE: Interface = Interface {
    reserved: std::ptr::null(),
    query_interface,
    add_ref,
    release,
    import,
};

/// One instance. `mdworker` holds a pointer to it, which is a pointer to
/// a pointer to the function table, as COM requires.
#[repr(C)]
struct Importer {
    interface: *const Interface,
    references: AtomicU32,
}

fn uuid(bytes: [u8; 16]) -> CFUUIDRef {
    let [
        b0,
        b1,
        b2,
        b3,
        b4,
        b5,
        b6,
        b7,
        b8,
        b9,
        b10,
        b11,
        b12,
        b13,
        b14,
        b15,
    ] = bytes;
    // SAFETY: Returns a constant UUID that CoreFoundation keeps for the
    // life of the process; the caller never releases it.
    unsafe {
        CFUUIDGetConstantUUIDWithBytes(
            std::ptr::null(),
            b0,
            b1,
            b2,
            b3,
            b4,
            b5,
            b6,
            b7,
            b8,
            b9,
            b10,
            b11,
            b12,
            b13,
            b14,
            b15,
        )
    }
}

/// The factory that `CFPlugInFactories` names. CFPlugIn calls it with the
/// type it wants; any type but the importer's gets null.
///
/// # Safety
///
/// `type_id` is a valid `CFUUIDRef` or null, as CFPlugIn passes it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn MetadataImporterPluginFactory(
    _allocator: CFAllocatorRef,
    type_id: CFUUIDRef,
) -> *mut c_void {
    if type_id.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: `type_id` is a valid UUID, checked for null above.
    let wanted = unsafe { CFUUIDGetUUIDBytes(type_id) };
    if wanted.0 != IMPORTER_TYPE {
        return std::ptr::null_mut();
    }
    let importer = Box::new(Importer {
        interface: &INTERFACE,
        references: AtomicU32::new(1),
    });
    // SAFETY: The factory UUID is a constant; CFPlugIn counts the instance
    // so that the bundle stays loaded while it lives.
    unsafe { CFPlugInAddInstanceForFactory(uuid(FACTORY)) };
    Box::into_raw(importer).cast()
}

/// # Safety
///
/// `this` is an instance from the factory, and `out` a writable pointer.
unsafe extern "C" fn query_interface(
    this: *mut c_void,
    wanted: CFUUIDBytes,
    out: *mut *mut c_void,
) -> HResult {
    if out.is_null() {
        return E_NOINTERFACE;
    }
    if wanted.0 == IMPORTER_INTERFACE || wanted.0 == UNKNOWN_INTERFACE {
        // SAFETY: As the function's contract says.
        unsafe {
            add_ref(this);
            *out = this;
        }
        S_OK
    } else {
        // SAFETY: `out` is writable.
        unsafe { *out = std::ptr::null_mut() };
        E_NOINTERFACE
    }
}

/// # Safety
///
/// `this` is a live instance from the factory.
unsafe extern "C" fn add_ref(this: *mut c_void) -> u32 {
    // SAFETY: A live instance.
    let importer = unsafe { &*this.cast::<Importer>() };
    importer.references.fetch_add(1, Ordering::AcqRel) + 1
}

/// # Safety
///
/// `this` is a live instance from the factory; after the last release it
/// is freed and must not be used.
unsafe extern "C" fn release(this: *mut c_void) -> u32 {
    // SAFETY: A live instance.
    let left = unsafe { &*this.cast::<Importer>() }
        .references
        .fetch_sub(1, Ordering::AcqRel)
        - 1;
    if left == 0 {
        // SAFETY: The last reference: the box from the factory is freed
        // once, and CFPlugIn may unload the bundle after this.
        unsafe {
            drop(Box::from_raw(this.cast::<Importer>()));
            CFPlugInRemoveInstanceForFactory(uuid(FACTORY));
        }
    }
    left
}

/// `ImporterImportData`: put the archive's names into `attributes`.
///
/// # Safety
///
/// `attributes` is the mutable dictionary and `path` the path string that
/// `mdworker` passes for this call.
unsafe extern "C" fn import(
    _this: *mut c_void,
    attributes: CFMutableDictionaryRef,
    _content_type: CFStringRef,
    path: CFStringRef,
) -> Boolean {
    if attributes.is_null() || path.is_null() {
        return 0;
    }
    // SAFETY: A valid CFString, as the contract says.
    let Some(path) = (unsafe { file_path(path) }) else {
        return 0;
    };
    let indexed = catch_unwind(AssertUnwindSafe(|| super::index(&path)));
    let Ok(indexed) = indexed else {
        return 0;
    };
    if let super::Indexed::Names(text) = indexed {
        let Ok(length) = CFIndex::try_from(text.len()) else {
            return 0;
        };
        // SAFETY: The bytes are valid UTF-8 and live for the call, which
        // copies them.
        let value = unsafe {
            CFStringCreateWithBytes(
                std::ptr::null(),
                text.as_ptr(),
                length,
                K_CF_STRING_ENCODING_UTF8,
                0,
            )
        };
        if value.is_null() {
            return 0;
        }
        // SAFETY: The dictionary retains the key and the value; this
        // function's own reference to the value is released after.
        unsafe {
            CFDictionarySetValue(attributes, kMDItemTextContent, value);
            CFRelease(value);
        }
    }
    1
}

/// The file system path of a CFString.
///
/// # Safety
///
/// `path` is a valid CFString.
unsafe fn file_path(path: CFStringRef) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: A valid CFString.
    let size = unsafe { CFStringGetMaximumSizeOfFileSystemRepresentation(path) };
    let length = usize::try_from(size).ok()?;
    // SAFETY: A valid CFString.
    if unsafe { CFStringGetLength(path) } == 0 || length == 0 {
        return None;
    }
    let mut buffer = vec![0u8; length];
    // SAFETY: The buffer has the size CoreFoundation asked for.
    let written =
        unsafe { CFStringGetFileSystemRepresentation(path, buffer.as_mut_ptr().cast(), size) };
    if written == 0 {
        return None;
    }
    let end = buffer.iter().position(|byte| *byte == 0)?;
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(&buffer[..end])))
}
