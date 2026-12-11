//! Drives `FormWindow` with its real AppKit views. AppKit needs the main
//! thread, so this is a program of its own and not a `#[test]`. No window is
//! put on screen: the process may not even be activated.
//!
//! `ARCFORGE_FORM_PICTURES=<directory>` also writes pictures of the windows,
//! which AppKit draws into bitmaps inside the process.
#![allow(unsafe_code)]

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    macos::main();
}

#[cfg(target_os = "macos")]
#[path = "form_window/macos.rs"]
mod macos;
