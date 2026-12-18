//! The Windows part: the WCX declarations, the worker's use of one module,
//! and the host's way to start a worker. All unsafe code of the research
//! library is here.

pub mod abi;
pub mod launch;
pub mod module;

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

/// `text` as a NUL-terminated UTF-16 string.
pub(crate) fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}
