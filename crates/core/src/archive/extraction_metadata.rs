//! Metadata that extraction can apply to objects it created and verified.

use std::io;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(not(any(windows, target_os = "macos")))]
use cap_fs_ext::{DirExt, SystemTimeSpec};
use cap_std::fs::{Dir, File};
use serde::Serialize;

use super::super::zip_metadata::policy::{
    EXPLICIT_DIRECTORY_TIME, can_restore_permissions, safe_extraction_mode,
};
use super::{ArchiveEntry, EntryId, EntryKind};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ExtractionTimeAction {
    Restore { utc_seconds: i64 },
    Unsupported { utc_seconds: i64 },
    Unknown,
    TimeZoneUnknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ExtractionPermissionsAction {
    Restore { source_mode: u32, safe_mode: u32 },
    Unknown,
    Unsupported { source_mode: u32 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ExtractionEntryMetadata {
    pub modification_time: ExtractionTimeAction,
    pub permissions: ExtractionPermissionsAction,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ExtractionMetadataItem {
    pub entry_id: EntryId,
    /// Output path before any Keep Both names shown in the placement preview.
    pub path: String,
    #[serde(flatten)]
    pub metadata: ExtractionEntryMetadata,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct ExtractionMetadataReport {
    pub modification_times_restored: u64,
    pub permissions_restored: u64,
}

impl ExtractionEntryMetadata {
    pub(super) fn from_entry(entry: &ArchiveEntry) -> Self {
        let directory = entry.kind == EntryKind::Directory;
        let modification_time = match entry.modified_time.utc_seconds {
            Some(utc_seconds) if !directory || EXPLICIT_DIRECTORY_TIME => {
                ExtractionTimeAction::Restore { utc_seconds }
            }
            Some(utc_seconds) => ExtractionTimeAction::Unsupported { utc_seconds },
            None if entry.modified_time.dos_seconds.is_some() => {
                ExtractionTimeAction::TimeZoneUnknown
            }
            None => ExtractionTimeAction::Unknown,
        };
        let permissions = match entry.posix_permissions {
            Some(source_mode) if can_restore_permissions(directory) => {
                ExtractionPermissionsAction::Restore {
                    source_mode,
                    safe_mode: safe_extraction_mode(source_mode, directory),
                }
            }
            Some(source_mode) => ExtractionPermissionsAction::Unsupported { source_mode },
            None => ExtractionPermissionsAction::Unknown,
        };
        Self {
            modification_time,
            permissions,
        }
    }

    pub(super) fn has_restorable_fields(self) -> bool {
        matches!(self.modification_time, ExtractionTimeAction::Restore { .. })
            || matches!(
                self.permissions,
                ExtractionPermissionsAction::Restore { .. }
            )
    }

    pub(super) fn restore_file(self, file: &File, path: &str) -> AppliedMetadata {
        self.apply(
            path,
            |time| set_file_time(file, time),
            |mode| set_permissions(|| Ok(file.try_clone()?.into_std()), mode),
        )
    }

    pub(super) fn restore_directory(self, directory: &Dir, path: &str) -> AppliedMetadata {
        self.apply(
            path,
            |time| {
                #[cfg(any(windows, target_os = "macos"))]
                {
                    let handle = directory.try_clone()?.into_std_file();
                    handle.set_modified(time)?;
                    handle.metadata()?.modified()
                }
                #[cfg(not(any(windows, target_os = "macos")))]
                {
                    directory.set_mtime(
                        ".",
                        SystemTimeSpec::Absolute(cap_std::time::SystemTime::from_std(time)),
                    )?;
                    Ok(directory.dir_metadata()?.modified()?.into_std())
                }
            },
            |mode| {
                #[cfg(target_os = "macos")]
                let open = || Ok(directory.try_clone()?.into_std_file());
                // Linux capability directories can be O_PATH and do not
                // support fchmod, so open the same directory for reading.
                #[cfg(not(target_os = "macos"))]
                let open = || Ok(directory.open(".")?.into_std());
                set_permissions(open, mode)
            },
        )
    }

    fn apply(
        self,
        path: &str,
        set_time: impl FnOnce(SystemTime) -> io::Result<SystemTime>,
        set_mode: impl FnOnce(u32) -> io::Result<()>,
    ) -> AppliedMetadata {
        let mut applied = AppliedMetadata::default();
        if let ExtractionTimeAction::Restore { utc_seconds } = self.modification_time {
            let duration = Duration::from_secs(utc_seconds.unsigned_abs());
            let desired = if utc_seconds < 0 {
                UNIX_EPOCH.checked_sub(duration)
            } else {
                UNIX_EPOCH.checked_add(duration)
            };
            let restored = desired
                .ok_or_else(|| io::Error::other("date is outside the system time range"))
                .and_then(|desired| {
                    if set_time(desired)? == desired {
                        Ok(desired)
                    } else {
                        Err(different_time())
                    }
                });
            applied.time = match restored {
                Ok(time) => Some(time),
                Err(error) => {
                    applied.warn(&error, path, "modification time");
                    None
                }
            };
        }
        if let ExtractionPermissionsAction::Restore { safe_mode, .. } = self.permissions {
            applied.mode = match set_mode(safe_mode) {
                Ok(()) => true,
                Err(error) => {
                    applied.warn(&error, path, "permissions");
                    false
                }
            };
        }
        applied
    }
}

#[derive(Default)]
pub(super) struct AppliedMetadata {
    /// The modification time restored and read back.
    time: Option<SystemTime>,
    mode: bool,
    warnings: Vec<String>,
}

/// What [`AppliedMetadata`] restored and counted, kept for a file that
/// something may change after it was restored.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Restored {
    pub(super) time: Option<SystemTime>,
    pub(super) mode: bool,
}

impl AppliedMetadata {
    fn warn(&mut self, error: &io::Error, path: &str, field: &str) {
        self.warnings
            .push(format!("Could not restore {field} for {path:?}: {error}"));
    }

    pub(super) fn restored(&self) -> Restored {
        Restored {
            time: self.time,
            mode: self.mode,
        }
    }

    pub(super) fn report(self, report: &mut super::ExtractionReport) {
        if let Some(counts) = &mut report.metadata {
            counts.modification_times_restored += u64::from(self.time.is_some());
            counts.permissions_restored += u64::from(self.mode);
        }
        report.warnings.extend(self.warnings);
    }
}

fn set_file_time(file: &File, time: SystemTime) -> io::Result<SystemTime> {
    file.try_clone()?.into_std().set_modified(time)?;
    Ok(file.metadata()?.modified()?.into_std())
}

fn different_time() -> io::Error {
    io::Error::other("the filesystem stored a different time")
}

/// Set the modification time restored on `file` again, through the open
/// file, and check what the filesystem stored.
pub(super) fn restore_time(file: &File, time: SystemTime) -> io::Result<()> {
    if set_file_time(file, time)? == time {
        Ok(())
    } else {
        Err(different_time())
    }
}

/// Give `file`'s owner write access while `apply` runs, when its mode
/// denies it, and put the mode back afterwards. macOS refuses to set
/// extended attributes on a file its mode makes read-only, even for its
/// owner. The error is from putting the mode back; a mode that could not be
/// changed is left as it was, and `apply` meets the refusal.
pub(super) fn with_owner_write<T>(file: &File, apply: impl FnOnce() -> T) -> (T, io::Result<()>) {
    #[cfg(unix)]
    {
        use cap_std::fs::PermissionsExt as _;
        use std::os::unix::fs::PermissionsExt as _;
        let read_only = file
            .metadata()
            .map(|metadata| metadata.permissions().mode() & 0o7777)
            .ok()
            .filter(|mode| mode & 0o200 == 0)
            .filter(|&mode| {
                let writable = std::fs::Permissions::from_mode(mode | 0o200);
                file.try_clone()
                    .and_then(|file| file.into_std().set_permissions(writable))
                    .is_ok()
            });
        let result = apply();
        let put_back = match read_only {
            Some(mode) => set_permissions(|| Ok(file.try_clone()?.into_std()), mode),
            None => Ok(()),
        };
        (result, put_back)
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        (apply(), Ok(()))
    }
}

#[cfg(unix)]
fn set_permissions(open: impl FnOnce() -> io::Result<std::fs::File>, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let file = open()?;
    file.set_permissions(std::fs::Permissions::from_mode(mode))?;
    if file.metadata()?.permissions().mode() & 0o7777 == mode {
        Ok(())
    } else {
        Err(io::Error::other(
            "the filesystem stored different permissions",
        ))
    }
}

#[cfg(not(unix))]
fn set_permissions(
    _open: impl FnOnce() -> io::Result<std::fs::File>,
    _mode: u32,
) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "POSIX permissions",
    ))
}
