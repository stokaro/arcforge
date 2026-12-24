//! Publication into a file already reserved by Midnight Commander extfs.

use std::fs;
use std::io::{self, Read, Write as _};
use std::path::{Component, Path};

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{File, Metadata, MetadataExt as _, OpenOptions, OpenOptionsExt as _};
use cap_std::time::SystemTime;
use rustix::fs::{FlockOperation, OFlags, flock};

use super::super::free_space::SpaceGuard;
use super::super::{
    ArchiveError, ArchiveSnapshot, CancellationToken, DownloadMark, EntryId, StreamLimits,
    StreamedEntry,
};
use super::{DestinationParent, EntryExportTarget, export_entry_to};

/// Lock the placeholder for this export. A process that another thread is
/// starting holds a copy of every open file for a moment, and with it the
/// lock, so a held lock is tried again for a short time before it counts as
/// another writer.
fn lock(file: &File) -> io::Result<()> {
    let deadline = std::time::Instant::now() + LOCK_WAIT;
    loop {
        match flock(file, FlockOperation::NonBlockingLockExclusive) {
            Err(rustix::io::Errno::WOULDBLOCK) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            result => return result.map_err(io::Error::from),
        }
    }
}

const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// A checked extfs placeholder held open for one export. The caller must pass
/// the operating MC process's `MC_TMPDIR` and its `copyout` filename.
pub struct McTemporaryOutput {
    target: DestinationParent,
    file: File,
}

impl McTemporaryOutput {
    pub fn open(host_tmpdir: &Path, path: &Path) -> Result<Self, ArchiveError> {
        let valid_leaf = path.file_name().is_some_and(|name| {
            name.as_encoded_bytes()
                .strip_prefix(b"extfs")
                .is_some_and(|suffix| {
                    suffix.len() >= 6 && suffix[..6].iter().all(u8::is_ascii_alphanumeric)
                })
        });
        let description =
            "MC copyout requires an extfs placeholder directly in its absolute MC_TMPDIR";
        if !host_tmpdir.is_absolute()
            || host_tmpdir
                .components()
                .any(|part| part == Component::ParentDir)
            || path.parent() != Some(host_tmpdir)
            || !valid_leaf
        {
            return Err(ArchiveError::InvalidDestination(description.into()));
        }
        let target = DestinationParent::open_file(path, description)?;
        check_root(&target)?;
        let reviewed = target.parent.symlink_metadata(&target.leaf)?;
        if !is_placeholder(&reviewed, 0) {
            return Err(ArchiveError::InvalidDestination(
                "MC copyout requires an empty, singly linked, user-owned mode-0600 file".into(),
            ));
        }
        let mut options = OpenOptions::new();
        options
            .write(true)
            .follow(FollowSymlinks::No)
            .custom_flags(OFlags::NONBLOCK.bits() as i32);
        let file = target.parent.open_with(&target.leaf, &options)?;
        lock(&file)?;
        let output = Self { target, file };
        let open = output.placeholder_metadata(0)?;
        if open.dev() != reviewed.dev() || open.ino() != reviewed.ino() {
            return Err(ArchiveError::DestinationChanged);
        }
        output.review_empty()?;
        Ok(output)
    }

    pub(super) fn review_empty(&self) -> Result<&DestinationParent, ArchiveError> {
        self.verify_target(0)?;
        Ok(&self.target)
    }

    fn verify_target(&self, length: u64) -> Result<(), ArchiveError> {
        self.target.verify_parent()?;
        check_root(&self.target).map_err(|_| ArchiveError::DestinationChanged)?;
        let open = self.placeholder_metadata(length)?;
        let named = self
            .target
            .parent
            .symlink_metadata(&self.target.leaf)
            .map_err(|_| ArchiveError::DestinationChanged)?;
        if !named.is_file() || named.dev() != open.dev() || named.ino() != open.ino() {
            return Err(ArchiveError::DestinationChanged);
        }
        Ok(())
    }

    fn placeholder_metadata(&self, length: u64) -> Result<Metadata, ArchiveError> {
        let metadata = self.file.metadata()?;
        if !is_placeholder(&metadata, length) {
            return Err(ArchiveError::DestinationChanged);
        }
        #[cfg(target_os = "macos")]
        if arcforge_platform_fs::has_extended_acl(&self.file)? {
            return Err(ArchiveError::InvalidDestination(
                "the MC temporary file has an extended ACL".into(),
            ));
        }
        Ok(metadata)
    }

    pub(super) fn copy_verified(
        &self,
        mut source: impl Read,
        length: u64,
        _mark: Option<&DownloadMark>,
        check: impl Fn() -> Result<(), ArchiveError>,
        confirm_source: impl FnOnce() -> Result<(), ArchiveError>,
        warnings: &mut Vec<String>,
    ) -> Result<(), ArchiveError> {
        self.verify_target(0)?;
        let mut written = 0;
        let mut modified = None;
        let result = (|| {
            let mut file = &self.file;
            // The stage already took its share of MC's folder; this copy
            // stops at the reserve too.
            let mut writer = SpaceGuard::new(&mut file, self.file.try_clone()?);
            let mut buffer = vec![0; 64 * 1024];
            while written < length {
                check()?;
                let count = (length - written).min(buffer.len() as u64) as usize;
                source.read_exact(&mut buffer[..count])?;
                let mut pending = &buffer[..count];
                while !pending.is_empty() {
                    check()?;
                    let metadata = self.placeholder_metadata(written)?;
                    if let Some(expected) = modified
                        && metadata.modified()? != expected
                    {
                        return Err(ArchiveError::DestinationChanged);
                    }
                    let n = match writer.write(pending) {
                        Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero).into()),
                        Ok(n) => n,
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(error) => return Err(error.into()),
                    };
                    written += n as u64;
                    pending = &pending[n..];
                    modified = Some(self.file.metadata()?.modified()?);
                }
            }
            crate::durable::sync_all(&self.file)?;
            confirm_source()?;
            check()?;
            self.verify_target(written)?;
            if let Some(expected) = modified
                && self.file.metadata()?.modified()? != expected
            {
                return Err(ArchiveError::DestinationChanged);
            }
            // The quarantine write is the last operation that can fail. A
            // failed copyout never installs a new mark or replaces one.
            #[cfg(target_os = "macos")]
            if let Some(mark) = _mark {
                mark.commit_to_host_temporary(&self.file)?;
            }
            Ok(())
        })();
        if written != 0
            && result.is_err()
            && let Err(error) = self.reset_placeholder(written, modified)
        {
            warnings.push(format!(
                "Could not reset the MC placeholder after copyout failed: {error}"
            ));
        }
        result
    }

    fn reset_placeholder(&self, written: u64, modified: Option<SystemTime>) -> io::Result<()> {
        // Only this held inode was written. Preserve any replacement at the
        // pathname and keep any new alias to the old inode untouched.
        let metadata = self.file.metadata()?;
        if metadata.nlink() == 0 {
            return Ok(());
        }
        if !is_placeholder(&metadata, written) || Some(metadata.modified()?) != modified {
            return Err(io::Error::other(
                "the original placeholder was changed outside this copyout",
            ));
        }
        self.file.set_len(0)?;
        crate::durable::sync_all(&self.file)
    }
}

fn check_root(target: &DestinationParent) -> Result<(), ArchiveError> {
    let metadata = target.parent.dir_metadata()?;
    if metadata.uid() != rustix::process::geteuid().as_raw()
        || metadata.mode() & 0o7777 != 0o700
        || !fs::symlink_metadata(&target.parent_path)?.is_dir()
    {
        return Err(ArchiveError::InvalidDestination(
            "MC_TMPDIR must be a user-owned mode-0700 directory".into(),
        ));
    }
    #[cfg(target_os = "macos")]
    if arcforge_platform_fs::has_extended_acl(&target.parent)? {
        return Err(ArchiveError::InvalidDestination(
            "MC_TMPDIR must not have an extended ACL".into(),
        ));
    }
    Ok(())
}

fn is_placeholder(metadata: &Metadata, length: u64) -> bool {
    metadata.is_file()
        && metadata.uid() == rustix::process::geteuid().as_raw()
        && metadata.mode() & 0o7777 == 0o600
        && metadata.nlink() == 1
        && metadata.len() == length
}

/// Export a selected entry to the verified temporary file reserved by MC.
/// A compatible host must wait for success before reading that file.
pub fn export_entry_to_mc_temporary(
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    view_revision: &str,
    target: McTemporaryOutput,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    warnings: &mut Vec<String>,
) -> Result<StreamedEntry, ArchiveError> {
    export_entry_to(
        snapshot,
        entry,
        view_revision,
        EntryExportTarget::Mc(target),
        None,
        limits,
        cancel,
        &mut |_| {},
        warnings,
    )
}
