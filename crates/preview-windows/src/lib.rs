//! ArcForge's preview handler for the Windows Explorer preview pane (#97).
//!
//! Explorer's preview host (`prevhost.exe`) loads this DLL out of process
//! and at low integrity, lends it the selected file as an `IStream`, and
//! gives it a window to draw in. The handler reads the archive's metadata
//! through the shared core on a worker thread and shows its folder
//! hierarchy in native Win32 controls. It never writes, extracts or
//! launches archive content.
//!
//! The outline, column and text rules below are portable and tested on
//! every platform. The COM server, its registration and the Win32 view are
//! in the private `windows` module, the crate's only FFI boundary; see the
//! crate README for the audited scope.

pub mod columns;
pub mod outline;
pub mod read_ahead;
pub mod registration;
pub mod text;

#[cfg(test)]
mod corpus_tests;
#[cfg(test)]
mod testing;

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;

/// The handler's class ID, `{204aa67f-c8c6-40db-b501-418ea1aa8498}`.
pub const CLSID: &str = "{204aa67f-c8c6-40db-b501-418ea1aa8498}";
