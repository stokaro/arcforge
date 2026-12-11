//! The physical memory Windows reports available.

use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// The physical memory that can be used without writing other memory to
/// the page file: standby, free and zeroed pages. `None` when the call
/// fails.
pub fn available_memory() -> Option<u64> {
    let mut status = MEMORYSTATUSEX {
        dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).ok()?,
        ..Default::default()
    };
    // SAFETY: `status` is a writable MEMORYSTATUSEX whose dwLength names
    // its size, as the call requires.
    let succeeded = unsafe { GlobalMemoryStatusEx(&raw mut status) };
    (succeeded != 0).then_some(status.ullAvailPhys)
}
