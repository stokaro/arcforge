//! The physical memory a process can take on macOS without paging out
//! others. This module has no AppKit dependencies.

use std::ffi::{CStr, c_char, c_int, c_void};

unsafe extern "C" {
    fn sysctlbyname(
        name: *const c_char,
        value: *mut c_void,
        length: *mut usize,
        new_value: *mut c_void,
        new_length: usize,
    ) -> c_int;
}

/// An unsigned counter `sysctl` reports, 32 or 64 bits wide.
fn counter(name: &CStr) -> Option<u64> {
    let mut value = [0_u8; 8];
    let mut length = value.len();
    // SAFETY: `name` ends with a NUL byte. `value` is writable for
    // `length` bytes, and the call sets `length` to the bytes it wrote. No
    // new value is given.
    let status = unsafe {
        sysctlbyname(
            name.as_ptr(),
            value.as_mut_ptr().cast(),
            &raw mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    match (status, length) {
        (0, 4) => Some(u64::from(u32::from_ne_bytes(value[..4].try_into().ok()?))),
        (0, 8) => Some(u64::from_ne_bytes(value)),
        _ => None,
    }
}

/// Free pages, purgeable ones, and pages of file data the system can drop
/// and read again: what Activity Monitor counts as neither app memory,
/// wired nor compressed. The counters do not overlap: the free count
/// leaves out speculative pages, which are file data read ahead and so
/// among the file pages, and purgeable pages are anonymous memory, which
/// the file pages leave out. `None` when a counter cannot be read.
pub fn available_memory() -> Option<u64> {
    let pages = [
        c"vm.page_free_count",
        c"vm.page_purgeable_count",
        c"vm.page_pageable_external_count",
    ]
    .into_iter()
    .map(counter)
    .sum::<Option<u64>>()?;
    pages.checked_mul(counter(c"vm.pagesize")?)
}
