//! Metadata that extraction can apply to objects it created and verified.

use std::io;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(not(any(windows, target_os = "macos")))]
use cap_fs_ext::{DirExt, SystemTimeSpec};
use cap_std::fs::{Dir, File, Metadata};
use io_lifetimes::AsFilelike;
use serde::Serialize;

use super::super::clock::from_local;
use super::super::destination::NEW_FILE;
use super::super::zip_metadata::policy::{
    EXPLICIT_DIRECTORY_TIME, can_restore_permissions, safe_extraction_mode,
};
use super::links::Identity;
use super::{ArchiveEntry, EntryId, EntryKind, ExtractionOptions, OutputAccess};
#[cfg(unix)]
use crate::archive::temporary::{Sensitivity, process_session};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ExtractionTimeAction {
    Restore {
        utc_seconds: i64,
    },
    /// The archive has only a local time and not its zone. It is taken for the
    /// local time of this computer.
    RestoreLocal {
        utc_seconds: i64,
    },
    Unsupported {
        utc_seconds: i64,
    },
    Unknown,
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
    /// Files for which the archive has no time, or one that no calendar has. They
    /// keep the time of the extraction.
    pub files_without_time: u64,
}

impl ExtractionEntryMetadata {
    /// What to restore of `entry`.
    pub(super) fn from_entry(entry: &ArchiveEntry, access: OutputAccess) -> Self {
        let directory = entry.kind == EntryKind::Directory;
        let time = entry.modified_time;
        let modification_time = match (time.utc_seconds, time.dos_seconds.and_then(from_local)) {
            (Some(utc_seconds), _) | (None, Some(utc_seconds))
                if directory && !EXPLICIT_DIRECTORY_TIME =>
            {
                ExtractionTimeAction::Unsupported { utc_seconds }
            }
            (Some(utc_seconds), _) => ExtractionTimeAction::Restore { utc_seconds },
            (None, Some(utc_seconds)) => ExtractionTimeAction::RestoreLocal { utc_seconds },
            (None, None) => ExtractionTimeAction::Unknown,
        };
        let permissions = match entry.posix_permissions {
            Some(source_mode) if can_restore_permissions(directory) => {
                ExtractionPermissionsAction::Restore {
                    source_mode,
                    safe_mode: safe_extraction_mode(source_mode) | held(access, directory),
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
        matches!(
            self.modification_time,
            ExtractionTimeAction::Restore { .. } | ExtractionTimeAction::RestoreLocal { .. }
        ) || matches!(
            self.permissions,
            ExtractionPermissionsAction::Restore { .. }
        )
    }

    pub(super) fn restore_file(self, file: &File, path: &str) -> AppliedMetadata {
        AppliedMetadata {
            unknown_time: self.modification_time == ExtractionTimeAction::Unknown,
            ..self.restore_open(file, path)
        }
    }

    fn restore_open(self, file: &File, path: &str) -> AppliedMetadata {
        self.apply(
            path,
            |time| set_file_time(file, time),
            |mode| set_permissions(file, mode),
            || file.metadata(),
        )
    }

    pub(super) fn restore_directory(self, directory: &Dir, path: &str) -> AppliedMetadata {
        // Linux O_PATH handles cannot be used with fchmod. When the
        // directory needs a mode, use the same readable handle for its
        // timestamp and the final check. A failed open must not prevent
        // an independent timestamp update.
        #[cfg(target_os = "linux")]
        if matches!(
            self.permissions,
            ExtractionPermissionsAction::Restore { .. }
        ) && let Ok(handle) = directory.open(".")
        {
            return self.restore_open(&handle, path);
        }
        self.apply(
            path,
            |time| {
                #[cfg(any(windows, target_os = "macos"))]
                {
                    set_file_time(directory, time)
                }
                #[cfg(not(any(windows, target_os = "macos")))]
                {
                    directory.set_mtime(
                        ".",
                        SystemTimeSpec::Absolute(cap_std::time::SystemTime::from_std(time)),
                    )
                }
            },
            |mode| {
                #[cfg(any(target_os = "macos", windows))]
                {
                    set_permissions(directory, mode)
                }
                // A Linux capability directory can be O_PATH. Open the
                // same directory for reading so fchmod can operate on it.
                #[cfg(not(any(target_os = "macos", windows)))]
                {
                    set_permissions(&directory.open(".")?, mode)
                }
            },
            || directory.dir_metadata(),
        )
    }

    fn apply(
        self,
        path: &str,
        set_time: impl FnOnce(SystemTime) -> io::Result<()>,
        set_mode: impl FnOnce(u32) -> io::Result<()>,
        read_back: impl FnOnce() -> io::Result<Metadata>,
    ) -> AppliedMetadata {
        let mut applied = AppliedMetadata::default();
        if let ExtractionTimeAction::Restore { utc_seconds }
        | ExtractionTimeAction::RestoreLocal { utc_seconds } = self.modification_time
        {
            let restored = system_time(utc_seconds)
                .ok_or_else(|| io::Error::other("date is outside the system time range"))
                .and_then(|time| set_time(time).map(|()| time));
            match restored {
                Ok(time) => applied.time = Some(time),
                Err(error) => applied.warn(&error, path, "modification time"),
            }
        }
        let mut mode = None;
        if let ExtractionPermissionsAction::Restore { safe_mode, .. } = self.permissions {
            match set_mode(safe_mode) {
                Ok(()) => mode = Some(safe_mode),
                Err(error) => applied.warn(&error, path, "permissions"),
            }
        }
        // Check the final state through the same handle. A failed write
        // or a value rounded by the filesystem affects only that field.
        if applied.time.is_some() || mode.is_some() {
            applied.verify(path, mode, read_back());
        }
        applied
    }
}

/// What an output gets without the option to preserve metadata, as from tar,
/// unzip and 7-Zip (#1159): the permissions that the archive has for it, as
/// far as the umask lets them, and its time. Nothing is said of what the file
/// system cannot store.
///
/// An output is created with its permissions, so the system itself takes the
/// umask from them, or adds the default ACL of the folder, and nobody can read
/// it a moment longer than afterwards. The owner keeps access to it until it is
/// written.
#[derive(Clone, Copy, Debug)]
pub(super) struct Usual {
    /// At most 0777: without the set-user-ID, set-group-ID and sticky bits.
    mode: u32,
    /// Seconds since 1970.
    time: Option<i64>,
    /// What its owner needs until it is complete.
    needed: u32,
}

/// The permissions of any new folder, before the umask.
const NEW_FOLDER: u32 = 0o777;

/// What the owner keeps whatever the archive says.
fn held(access: OutputAccess, directory: bool) -> u32 {
    match (access, directory) {
        (OutputAccess::Held, true) => 0o700,
        (OutputAccess::Held, false) => 0o400,
        _ => 0,
    }
}

impl Usual {
    /// For an output of `entry`, or for a folder that no entry describes.
    pub(super) fn of(
        entry: Option<&ArchiveEntry>,
        directory: bool,
        options: &ExtractionOptions,
    ) -> Self {
        let (new, private, needed) = if directory {
            (NEW_FOLDER, 0o700, 0o700)
        } else {
            (NEW_FILE, 0o600, 0o600)
        };
        let archived = entry.and_then(|entry| entry.posix_permissions);
        let time = entry.filter(|_| !options.new_times).and_then(|entry| {
            match ExtractionEntryMetadata::from_entry(entry, options.access).modification_time {
                ExtractionTimeAction::Restore { utc_seconds }
                | ExtractionTimeAction::RestoreLocal { utc_seconds } => Some(utc_seconds),
                _ => None,
            }
        });
        Self {
            mode: match options.access {
                OutputAccess::Private => private,
                access => archived.map_or(new, safe_extraction_mode) | held(access, directory),
            },
            time,
            needed,
        }
    }

    /// The mode to create the output with.
    pub(super) fn to_create(self) -> u32 {
        self.mode | self.needed
    }

    /// Give a file that was made in a private folder, where only its owner has
    /// access, what it gets under its name.
    #[cfg(unix)]
    pub(super) fn open_up(self, file: &File) -> io::Result<()> {
        let mode = (self.mode & !umask()) | self.needed;
        if mode == self.needed {
            return Ok(());
        }
        set_permissions(file, mode)
    }

    /// Whether [`Self::finish_directory`] has something to do for a folder
    /// that was made with these permissions.
    #[cfg(unix)]
    pub(super) fn waits(self) -> bool {
        self.time.is_some() || self.mode & self.needed != self.needed
    }

    /// The same for a folder that may have those of any new one.
    pub(super) fn waits_for_any(self) -> bool {
        self.time.is_some() || self.mode != NEW_FOLDER
    }

    /// Give the complete `file` its time and take the access from its owner
    /// that the archive does not give. Returns the time it has now.
    pub(super) fn finish_file(self, file: &File) -> Restored {
        let time = self.time.and_then(system_time);
        let restored = Restored {
            time: time.filter(|&time| set_file_time(file, time).is_ok()),
            ..Restored::default()
        };
        if self.mode & self.needed != self.needed {
            self.narrow(file, || file.metadata());
        }
        restored
    }

    /// The same for a folder, after everything in it.
    #[cfg(unix)]
    pub(super) fn finish_directory(self, directory: &Dir) {
        // Linux O_PATH handles cannot be used with fchmod.
        let Ok(handle) = directory.open(".") else {
            return;
        };
        self.narrow(&handle, || handle.metadata());
        if let Some(time) = self.time.and_then(system_time) {
            let _ = set_file_time(&handle, time);
        }
    }

    /// Take the permissions away that the archive does not give. What the
    /// umask left out stays out.
    fn narrow(self, object: &impl AsFilelike, metadata: impl FnOnce() -> io::Result<Metadata>) {
        #[cfg(unix)]
        {
            use cap_std::fs::PermissionsExt;
            if let Ok(metadata) = metadata() {
                let mode = metadata.permissions().mode() & 0o7777;
                let narrow = mode & (self.mode | 0o7000);
                if narrow != mode {
                    let _ = set_permissions(object, narrow);
                }
            }
        }
        #[cfg(not(unix))]
        let _ = (object, metadata);
    }
}

fn system_time(utc_seconds: i64) -> Option<SystemTime> {
    let duration = Duration::from_secs(utc_seconds.unsigned_abs());
    if utc_seconds < 0 {
        UNIX_EPOCH.checked_sub(duration)
    } else {
        UNIX_EPOCH.checked_add(duration)
    }
}

/// What the process takes from the permissions of a new file, for a file that
/// was made in a private folder and gets a public name. The only call that
/// asks for the umask also sets it, for all threads, so a private file tells it.
#[cfg(unix)]
pub(super) fn umask() -> u32 {
    fn measured() -> io::Result<u32> {
        use cap_std::fs::{OpenOptionsExt, PermissionsExt};
        let folder = process_session()
            .map_err(io::Error::other)?
            .private_folder("umask", Sensitivity::Ordinary)
            .map_err(io::Error::other)?;
        let mut options = cap_std::fs::OpenOptions::new();
        options.write(true).create_new(true).mode(0o777);
        let file = folder.dir().open_with("probe", &options)?;
        Ok(!file.metadata()?.permissions().mode() & 0o777)
    }
    // ArcForge never changes it.
    static UMASK: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    if let Some(&umask) = UMASK.get() {
        return umask;
    }
    match measured() {
        Ok(umask) => *UMASK.get_or_init(|| umask),
        // Without an answer only the owner gets access.
        Err(_) => 0o077,
    }
}

#[derive(Default)]
pub(super) struct AppliedMetadata {
    /// The modification time restored and read back.
    time: Option<SystemTime>,
    mode: bool,
    /// It is a file, and the archive has no time for it.
    unknown_time: bool,
    /// A streamed entry can be the source of a hard link later in the archive.
    pub(super) identity: Option<Identity>,
    warnings: Vec<String>,
}

/// What [`AppliedMetadata`] restored and counted, kept for a file that
/// something may change after it was restored.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Restored {
    pub(super) time: Option<SystemTime>,
    pub(super) mode: bool,
    pub(super) unknown_time: bool,
}

impl AppliedMetadata {
    fn verify(&mut self, path: &str, mode: Option<u32>, observed: io::Result<Metadata>) {
        let metadata = match observed {
            Ok(metadata) => metadata,
            Err(error) => {
                if self.time.take().is_some() {
                    self.warn(&error, path, "modification time");
                }
                if mode.is_some() {
                    self.warn(&error, path, "permissions");
                }
                return;
            }
        };
        #[cfg(unix)]
        {
            self.identity = Some(Identity::from_metadata(&metadata));
        }
        if let Some(time) = self.time
            && let Err(error) = check_time(&metadata, time)
        {
            self.time = None;
            self.warn(&error, path, "modification time");
        }
        if let Some(mode) = mode {
            match check_mode(&metadata, mode) {
                Ok(()) => self.mode = true,
                Err(error) => self.warn(&error, path, "permissions"),
            }
        }
    }

    fn warn(&mut self, error: &io::Error, path: &str, field: &str) {
        self.warnings
            .push(format!("Could not restore {field} for {path:?}: {error}"));
    }

    pub(super) fn restored(&self) -> Restored {
        Restored {
            time: self.time,
            mode: self.mode,
            unknown_time: self.unknown_time,
        }
    }

    pub(super) fn report(self, report: &mut super::ExtractionReport) {
        if let Some(counts) = &mut report.metadata {
            counts.modification_times_restored += u64::from(self.time.is_some());
            counts.permissions_restored += u64::from(self.mode);
            counts.files_without_time += u64::from(self.unknown_time);
        }
        report.warnings.extend(self.warnings);
    }
}

// Borrow the open object for both the update and the read back. This
// neither consumes the writer's handle nor needs a spare descriptor.
fn set_file_time(file: &impl AsFilelike, time: SystemTime) -> io::Result<()> {
    file.as_filelike_view::<std::fs::File>().set_modified(time)
}

fn check_time(metadata: &Metadata, time: SystemTime) -> io::Result<()> {
    if metadata.modified()?.into_std() == time {
        Ok(())
    } else {
        Err(io::Error::other("the filesystem stored a different time"))
    }
}

/// Set the modification time restored on `file` again, through the open
/// file, and check what the filesystem stored.
pub(super) fn restore_time(file: &File, time: SystemTime) -> io::Result<()> {
    set_file_time(file, time)?;
    check_time(&file.metadata()?, time)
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
                file.as_filelike_view::<std::fs::File>()
                    .set_permissions(writable)
                    .is_ok()
            });
        let result = apply();
        let put_back = match read_only {
            Some(mode) => {
                set_permissions(file, mode).and_then(|()| check_mode(&file.metadata()?, mode))
            }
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
fn set_permissions(file: &impl AsFilelike, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.as_filelike_view::<std::fs::File>()
        .set_permissions(std::fs::Permissions::from_mode(mode))
}

#[cfg(unix)]
fn check_mode(metadata: &Metadata, mode: u32) -> io::Result<()> {
    use cap_std::fs::MetadataExt;
    if metadata.mode() & 0o7777 == mode {
        Ok(())
    } else {
        Err(io::Error::other(
            "the filesystem stored different permissions",
        ))
    }
}

#[cfg(not(unix))]
fn set_permissions(_file: &impl AsFilelike, _mode: u32) -> io::Result<()> {
    Err(unsupported_mode())
}

#[cfg(not(unix))]
fn check_mode(_metadata: &Metadata, _mode: u32) -> io::Result<()> {
    Err(unsupported_mode())
}

#[cfg(not(unix))]
fn unsupported_mode() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "POSIX permissions")
}

#[cfg(all(test, unix))]
#[test]
fn metadata_readback_reports_field_errors_independently() {
    use cap_std::fs::MetadataExt;
    let input = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
    let file = File::from_std(input);
    let mode = file.metadata().unwrap().mode() & 0o7777;
    let plan = ExtractionEntryMetadata {
        modification_time: ExtractionTimeAction::Restore { utc_seconds: 1 },
        permissions: ExtractionPermissionsAction::Restore {
            source_mode: mode,
            safe_mode: mode,
        },
    };
    // These callbacks simulate a failed time write and a successful
    // mode write. They never alter the source of the test metadata.
    let one = plan.apply(
        "file",
        |_| Err(io::Error::other("write denied")),
        |_| Ok(()),
        || file.metadata(),
    );
    assert!(one.time.is_none());
    assert!(one.mode);
    assert_eq!(one.identity, Some(Identity::of(&file).unwrap()));
    assert_eq!(one.warnings.len(), 1);
    assert!(one.warnings[0].contains("modification time"));
    let both = plan.apply(
        "file",
        |_| Ok(()),
        |_| Ok(()),
        || Err(io::Error::other("read failed")),
    );
    assert!(both.time.is_none());
    assert!(!both.mode);
    assert!(both.identity.is_none());
    assert_eq!(both.warnings.len(), 2);
    assert!(both.warnings[0].contains("modification time"));
    assert!(both.warnings[1].contains("permissions"));
}
