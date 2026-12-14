//! Resolve a group container only for a process that claims the group.

use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{self, NonNull};

use objc2_core_foundation::{CFArray, CFRetained, CFString, CFType};
use objc2_foundation::{NSFileManager, NSString};

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecTaskCreateFromSelf(allocator: *const c_void) -> *mut CFType;
    fn SecTaskCopyValueForEntitlement(
        task: &CFType,
        entitlement: &CFString,
        error: *mut c_void,
    ) -> *mut CFType;
}

/// Find the shared container for `group` using Foundation. Checking the
/// process entitlement first keeps unbundled builds away from a directory
/// that macOS otherwise may name even for a nonmember.
pub fn application_group_container(group: &str) -> Option<PathBuf> {
    // SAFETY: Null requests the default allocator. A nonnull task is
    // returned under the Core Foundation Create rule.
    let task = NonNull::new(unsafe { SecTaskCreateFromSelf(ptr::null()) })?;
    // SAFETY: A retained CFType returned by the Create call above.
    let task = unsafe { CFRetained::from_raw(task) };
    let entitlement = CFString::from_str("com.apple.security.application-groups");
    // SAFETY: The task and entitlement are alive. No CFError is requested.
    let value = NonNull::new(unsafe {
        SecTaskCopyValueForEntitlement(&task, &entitlement, ptr::null_mut())
    })?;
    // SAFETY: The Copy call gives this caller one owned reference.
    let groups = unsafe { CFRetained::from_raw(value) }
        .downcast::<CFArray>()
        .ok()?;
    // SAFETY: Security returns a property-list array with Core Foundation
    // values. Each value is checked for its string type below.
    let groups: &CFArray<CFType> = unsafe { groups.cast_unchecked() };
    let identifier = CFString::from_str(group);
    let entitled = (0..groups.len()).any(|index| {
        groups
            .get(index)
            .and_then(|item| item.downcast::<CFString>().ok())
            .is_some_and(|item| *item == *identifier)
    });
    if !entitled {
        return None;
    }

    objc2::rc::autoreleasepool(|_| {
        NSFileManager::defaultManager()
            .containerURLForSecurityApplicationGroupIdentifier(&NSString::from_str(group))
            .and_then(|url| url.to_file_path())
            .filter(|path| path.is_dir())
    })
}
