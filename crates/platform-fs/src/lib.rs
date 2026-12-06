//! Native filesystem operations, independent of ArcForge's archive model and UI.

#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../../platform-windows/src/filesystem.rs"]
mod windows;

#[cfg(windows)]
pub use windows::{
    FileIdentity, INPUT_METADATA_ACCESS, PUBLICATION_ACCESS, READ_WITHOUT_WRITE_SHARING,
    REPLACEMENT_ACCESS, REPLACEMENT_SHARING, STAGED_ACCESS, VolumeSpace, create_metadata_directory,
    create_stage_directory, current_user_sid, discard_open_file, file_attributes, file_change_time,
    file_inheritance, input_file_identity, make_private_directory, open_directory_security,
    open_for_removal, open_input_metadata, owned_by_current_user, publish_open_file, remote_volume,
    replace_open_file, volume_space,
};

#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../../platform-windows/src/console.rs"]
mod windows_console;

/// The console, read without echo, for the command-line password prompt,
/// and the handler for the console's requests to end the process.
#[cfg(windows)]
pub use windows_console::{ConsoleModeRestore, RawConsole, on_console_interrupt};

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
#[path = "../../platform-macos/src/filesystem.rs"]
mod macos;

#[cfg(target_os = "macos")]
pub use macos::{
    InheritedAcl, clear_staging_acl, directory_has_mutating_grants,
    directory_inherits_mutating_grants, has_extended_acl, inherited_acl,
};

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
#[path = "../../platform-macos/src/keychain.rs"]
mod macos_keychain;

#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../../platform-windows/src/credentials.rs"]
mod windows_credentials;

#[cfg(target_os = "linux")]
#[path = "../../platform-linux/src/secret_service.rs"]
mod linux_secret_service;

mod credentials;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
#[path = "../../platform-macos/src/memory.rs"]
mod macos_memory;

#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../../platform-windows/src/memory.rs"]
mod windows_memory;

#[cfg(target_os = "linux")]
#[path = "../../platform-linux/src/memory.rs"]
mod linux_memory;

// The physical memory this process can take now without making the
// system page other memory out, as each platform measures it; `None`
// where the platform does not say, or the query failed.
#[cfg(target_os = "linux")]
pub use linux_memory::available_memory;
#[cfg(target_os = "macos")]
pub use macos_memory::available_memory;
#[cfg(windows)]
pub use windows_memory::available_memory;

/// The physical memory this process can take now: unknown here.
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
pub fn available_memory() -> Option<u64> {
    None
}

/// The operating system's credential store, for remembered archive
/// passwords (#49).
pub use credentials::{NativeCredentials, NativeKind, StoreFailure};
