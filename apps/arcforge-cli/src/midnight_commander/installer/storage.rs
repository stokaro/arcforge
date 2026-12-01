use std::fs;
use std::io::{self, Read, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::Path;

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::ambient_authority;
use cap_std::fs::{
    Dir, File, MetadataExt as _, OpenOptions, OpenOptionsExt as _, Permissions, PermissionsExt as _,
};
use rustix::fs::{FlockOperation, OFlags, RenameFlags, flock, renameat_with};

use super::super::report::verify_directory;
use super::ownership::{Edit, hash};

const MAX_FILE_BYTES: u64 = 1024 * 1024;

#[derive(PartialEq, Eq)]
pub(super) struct Snapshot {
    pub bytes: Vec<u8>,
    mode: u32,
    identity: (u64, u64),
}

impl Snapshot {
    pub fn check_backup(&self, original: &Self) -> io::Result<()> {
        if self.bytes != original.bytes || self.mode != 0o600 {
            return Err(io::Error::other(
                "the planned backup already exists with different contents or permissions",
            ));
        }
        Ok(())
    }
}

pub(super) fn backup_name(
    config: &Path,
    file: &str,
    existing: Option<&Snapshot>,
    edit: &Edit,
) -> io::Result<Option<String>> {
    if let Edit::Write(bytes) = edit {
        verify_size(bytes)?;
    }
    let Some(existing) = existing.filter(|_| !matches!(edit, Edit::None)) else {
        return Ok(None);
    };
    let name = format!(".{file}.arcforge-backup-{}", hash(&existing.bytes));
    if let Some(backup) = read_user(config, &name)? {
        backup.check_backup(existing)?;
    }
    Ok(Some(name))
}

fn verify_size(bytes: &[u8]) -> io::Result<()> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(io::Error::other(
            "resulting Midnight Commander configuration exceeds 1 MiB",
        ));
    }
    Ok(())
}

pub(super) fn read_source(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(OFlags::NONBLOCK.bits() as i32)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !file.metadata()?.is_file() {
        return Err(io::Error::other(
            "expected a regular Midnight Commander file",
        ));
    }
    bounded(file).map(Some)
}

pub(super) fn read_user(config: &Path, name: &str) -> io::Result<Option<Snapshot>> {
    let config = match Dir::open_ambient_dir(config, ambient_authority()) {
        Ok(config) => config,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    verify_config(&config)?;
    read_named(&config, name)
}

fn verify_config(config: &Dir) -> io::Result<()> {
    verify_directory(config, 0o022)?;
    #[cfg(target_os = "macos")]
    reject_acl(config)?;
    Ok(())
}

fn reject_acl(file: &impl std::os::fd::AsFd) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    let has_acl = arcforge_platform_fs::has_extended_acl(file)?;
    #[cfg(target_os = "linux")]
    let has_acl = match rustix::fs::fgetxattr_query(file, "system.posix_acl_access") {
        Ok(_) => true,
        Err(rustix::io::Errno::NODATA | rustix::io::Errno::NOTSUP) => false,
        Err(error) => return Err(error.into()),
    };
    if has_acl {
        return Err(io::Error::other(
            "the profile uses an extended ACL; review the permissions before editing its configuration",
        ));
    }
    Ok(())
}

fn read_named(dir: &Dir, name: &str) -> io::Result<Option<Snapshot>> {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .follow(FollowSymlinks::No)
        .custom_flags(OFlags::NONBLOCK.bits() as i32);
    let file = match dir.open_with(name, &options) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o022 != 0
    {
        return Err(io::Error::other(
            "expected a user-owned regular file with exclusive write access",
        ));
    }
    reject_acl(&file)?;
    Ok(Some(Snapshot {
        bytes: bounded(file)?,
        mode: meta.mode() & 0o777,
        identity: (meta.dev(), meta.ino()),
    }))
}

fn bounded(file: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(io::Error::other(
            "Midnight Commander configuration exceeds 1 MiB",
        ));
    }
    Ok(bytes)
}

pub(super) fn apply(
    path: &Path,
    name: &str,
    expected: Option<&Snapshot>,
    edit: &Edit,
    backup: Option<&str>,
) -> io::Result<()> {
    if matches!(edit, Edit::None) {
        return Ok(());
    }
    if matches!(edit, Edit::Write(_)) && expected.is_none() {
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(path)?;
    }
    let config = Dir::open_ambient_dir(path, ambient_authority())?;
    verify_config(&config)?;
    let held = config.open(".")?;
    flock(&held, FlockOperation::NonBlockingLockExclusive)
        .map_err(|error| io::Error::other(format!("could not lock the user profile: {error}")))?;
    confirm(path, &config, name, expected)?;
    if let (Some(expected), Some(backup)) = (expected, backup) {
        match read_named(&config, backup)? {
            Some(existing) => existing.check_backup(expected)?,
            None => {
                let staged = Stage::write(&config, &expected.bytes, 0o600)?;
                staged.publish(backup, false)?;
            }
        }
        held.sync_all()?;
    }
    match edit {
        Edit::None => unreachable!("checked no-op"),
        Edit::Write(bytes) => {
            let mode = expected.map_or(0o600, |file| file.mode);
            let staged = Stage::write(&config, bytes, mode)?;
            confirm(path, &config, name, expected)?;
            staged.publish(name, expected.is_some())?;
        }
        Edit::Remove => {
            confirm(path, &config, name, expected)?;
            config.remove_file(name)?;
        }
    }
    held.sync_all()
}

fn confirm(path: &Path, config: &Dir, name: &str, expected: Option<&Snapshot>) -> io::Result<()> {
    verify_config(config)?;
    let named = fs::metadata(path)?;
    let held = config.dir_metadata()?;
    if !named.is_dir()
        || named.dev() != held.dev()
        || named.ino() != held.ino()
        || read_named(config, name)?.as_ref() != expected
    {
        return Err(io::Error::other(
            "the user configuration or profile directory changed; review the plan again",
        ));
    }
    Ok(())
}

struct Stage<'a> {
    directory: &'a Dir,
    name: String,
    committed: bool,
}

impl<'a> Stage<'a> {
    fn write(directory: &'a Dir, bytes: &[u8], mode: u32) -> io::Result<Self> {
        verify_size(bytes)?;
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(io::Error::other)?;
        let name = format!(".arcforge-profile-{:032x}.tmp", u128::from_ne_bytes(random));
        let mut options = OpenOptions::new();
        options
            .write(true)
            .create_new(true)
            .mode(0o600)
            .follow(FollowSymlinks::No);
        let mut file: File = directory.open_with(&name, &options)?;
        let stage = Self {
            directory,
            name,
            committed: false,
        };
        #[cfg(target_os = "macos")]
        arcforge_platform_fs::clear_staging_acl(&file)?;
        #[cfg(target_os = "linux")]
        match rustix::fs::fremovexattr(&file, "system.posix_acl_access") {
            Ok(()) | Err(rustix::io::Errno::NODATA | rustix::io::Errno::NOTSUP) => {}
            Err(error) => return Err(error.into()),
        }
        file.write_all(bytes)?;
        file.set_permissions(Permissions::from_mode(mode))?;
        file.sync_all()?;
        Ok(stage)
    }

    fn publish(mut self, name: &str, replace: bool) -> io::Result<()> {
        if replace {
            self.directory.rename(&self.name, self.directory, name)?;
        } else {
            renameat_with(
                self.directory,
                &self.name,
                self.directory,
                name,
                RenameFlags::NOREPLACE,
            )?;
        }
        self.committed = true;
        Ok(())
    }
}

impl Drop for Stage<'_> {
    fn drop(&mut self) {
        if !self.committed {
            let _ = self.directory.remove_file(&self.name);
        }
    }
}
