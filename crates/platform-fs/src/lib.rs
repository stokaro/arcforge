//! Native filesystem operations, independent of ArcForge's archive model and UI.

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub mod archive_folders;

#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "windows/filesystem.rs"]
mod windows;

#[cfg(windows)]
pub use windows::{
    FileIdentity, INPUT_METADATA_ACCESS, OpenedLink, PUBLICATION_ACCESS,
    READ_WITHOUT_WRITE_SHARING, REPLACEMENT_ACCESS, REPLACEMENT_SHARING, STAGED_ACCESS,
    SymbolicTarget, VolumeSpace, create_metadata_directory, create_stage_directory,
    current_user_sid, discard_open_file, file_attributes, file_change_time, file_inheritance,
    file_system_name, input_file_identity, make_private_directory, open_directory_security,
    open_for_removal, open_input_metadata, open_to_move, opened_link, owned_by_current_user,
    publish_open_file, remote_volume, remove_open_item, replace_open_file, volume_space,
    write_access,
};

#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "windows/console.rs"]
mod windows_console;

/// The console, read without echo, for the command-line password prompt,
/// and the handler for the console's requests to end the process.
#[cfg(windows)]
pub use windows_console::{ConsoleModeRestore, ConsoleRequest, RawConsole, on_console_interrupt};

#[cfg(any(windows, test))]
mod time_zone_rule;

#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "windows/time_zone.rs"]
mod windows_time_zone;

#[cfg(windows)]
pub use windows_time_zone::{SystemTimeZone, system_time_zone};

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
#[path = "macos/filesystem.rs"]
mod macos;

#[cfg(target_os = "macos")]
pub use macos::{
    InheritedAcl, case_sensitive, clear_staging_acl, data_write_count,
    directory_has_mutating_grants, directory_inherits_mutating_grants, has_extended_acl,
    inherited_acl, is_locked, stores_extended_attributes, unlock, volume_uuid,
};

#[cfg(target_os = "macos")]
#[path = "macos/replacement.rs"]
mod macos_replacement;

#[cfg(target_os = "macos")]
pub use macos_replacement::replacement_folder;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
#[path = "macos/app_group.rs"]
mod macos_app_group;

#[cfg(target_os = "macos")]
pub use macos_app_group::application_group_container;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
#[path = "macos/quarantine.rs"]
mod macos_quarantine;

#[cfg(target_os = "macos")]
pub use macos_quarantine::mark_downloaded;

#[cfg(all(feature = "password-store", target_os = "macos"))]
#[allow(unsafe_code)]
#[path = "macos/keychain.rs"]
mod macos_keychain;

#[cfg(all(feature = "password-store", windows))]
#[allow(unsafe_code)]
#[path = "windows/credentials.rs"]
mod windows_credentials;

#[cfg(all(feature = "password-store", target_os = "linux"))]
#[path = "linux/secret_service.rs"]
mod linux_secret_service;

mod credentials;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
#[path = "macos/memory.rs"]
mod macos_memory;

#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "windows/memory.rs"]
mod windows_memory;

#[cfg(target_os = "linux")]
#[path = "linux/memory.rs"]
mod linux_memory;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
#[path = "macos/processes.rs"]
mod macos_processes;

/// The running processes, to end a program with everything it started, and
/// the signals this process ignores.
#[cfg(target_os = "macos")]
pub use macos_processes::{RunningProcess, running_processes, signal_is_ignored};

#[cfg(target_os = "freebsd")]
#[allow(unsafe_code)]
mod freebsd;
#[cfg(target_os = "freebsd")]
pub use freebsd::{rename_exclusive, signal_is_ignored};

#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "windows/job.rs"]
mod windows_job;

/// A program in a job object, to end it with everything it started.
#[cfg(windows)]
pub use windows_job::ProcessJob;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
#[path = "macos/trash.rs"]
mod system_trash;
#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "windows/recycle_bin.rs"]
mod system_trash;
#[cfg(target_os = "linux")]
#[path = "linux/trash.rs"]
mod system_trash;

/// Why [`move_to_trash`] cannot work on this system, or `None` when it can be
/// tried. A volume can still refuse an item.
pub fn trash_unavailable() -> Option<String> {
    #[cfg(target_os = "linux")]
    return system_trash::trash_unavailable();
    #[cfg(any(target_os = "macos", windows))]
    return None;
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    return Some("this system has no Trash that ArcForge knows".into());
}

/// Move a file or a folder to the Trash, or to the Recycle Bin, and say
/// where it is there when the system tells. It shows nothing and asks
/// nothing. An item the Trash does not take is an error and stays; nothing
/// is ever deleted for good. The error is a sentence for the user.
pub fn move_to_trash(path: &std::path::Path) -> Result<Option<std::path::PathBuf>, String> {
    #[cfg(target_os = "macos")]
    return system_trash::trash(path);
    #[cfg(windows)]
    return system_trash::recycle(path);
    #[cfg(target_os = "linux")]
    return system_trash::trash(path).map(|()| None);
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    {
        let _ = path;
        Err("This system has no Trash that ArcForge knows".into())
    }
}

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
