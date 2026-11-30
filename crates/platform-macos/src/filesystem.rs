//! Darwin filesystem operations. This module has no AppKit dependencies.

use std::ffi::{c_int, c_void};
use std::io;
use std::os::fd::{AsFd, AsRawFd};
use std::ptr::NonNull;

// Darwin sys/acl.h. The ACL handle belongs to the platform C library.
const ACL_TYPE_EXTENDED: c_int = 0x0000_0100;

unsafe extern "C" {
    fn acl_init(count: c_int) -> *mut c_void;
    fn acl_set_fd_np(fd: c_int, acl: *mut c_void, acl_type: c_int) -> c_int;
    fn acl_free(acl: *mut c_void) -> c_int;
}

/// Remove inherited ACL grants from an opened private staging directory.
pub fn clear_directory_acl(directory: &impl AsFd) -> io::Result<()> {
    // SAFETY: A count of zero requests an empty Darwin ACL.
    let acl = NonNull::new(unsafe { acl_init(0) }).ok_or_else(io::Error::last_os_error)?;
    // SAFETY: The ACL belongs to acl_init and both the ACL and borrowed fd
    // stay live through the synchronous system call.
    let result = if unsafe {
        acl_set_fd_np(
            directory.as_fd().as_raw_fd(),
            acl.as_ptr(),
            ACL_TYPE_EXTENDED,
        )
    } == 0
    {
        Ok(())
    } else {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Unsupported {
            Ok(())
        } else {
            Err(error)
        }
    };
    // SAFETY: Release precisely the ACL allocated above, after its last use.
    unsafe { acl_free(acl.as_ptr()) };
    result
}
