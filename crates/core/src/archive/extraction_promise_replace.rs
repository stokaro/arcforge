//! A replacement explicitly approved for a native file promise.

use std::io;
use std::path::{Path, PathBuf};

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, File, OpenOptions, OpenOptionsExt};
use rustix::fs::{OFlags, RenameFlags, renameat_with};
use same_file::Handle;

use super::{
    ArchiveError, ArchiveSnapshot, CancellationToken, ExistingRoot, Quoted, ReplacementStage,
    disk_names, promise_filename, source_identity, stage, verify_named_file,
};
use crate::archive::inputs::InputStamp;

/// Holds the folder and the regular file shown in a native conflict review.
/// The archive's normal extraction path still checks the entry and stages its
/// bytes before publishing the replacement.
pub struct ReviewedPromiseReplacement {
    pub(super) root: ExistingRoot,
    pub(super) file: ReviewedFile,
}

impl ReviewedPromiseReplacement {
    pub fn review(snapshot: &ArchiveSnapshot, destination: &Path) -> Result<Self, ArchiveError> {
        let name = promise_filename(destination)?;
        let folder = destination
            .parent()
            .ok_or(ArchiveError::DestinationChanged)?;
        let root = ExistingRoot::open(folder)?;
        if let Some(exposure) = stage::exposure(&root.dir)? {
            return Err(ArchiveError::Unsupported(format!(
                "use Extract to review a replacement in this folder: it {}",
                exposure.text()
            )));
        }
        let invalid = || ArchiveError::InvalidDestination("choose an existing regular file".into());
        if !root.dir.symlink_metadata(name)?.is_file() {
            return Err(invalid());
        }
        // The question was about the name, not about the file that the disk
        // finds by it.
        if disk_names::is_another(&root.dir, name) {
            return Err(ArchiveError::InvalidDestination(format!(
                "the disk finds another file by the name {}",
                Quoted(name)
            )));
        }
        let mut options = OpenOptions::new();
        // Another process could change the name to a FIFO between the stat
        // and open. Opening it for a stat must never wait for a writer.
        options
            .read(true)
            .follow(FollowSymlinks::No)
            .custom_flags(OFlags::NONBLOCK.bits() as i32);
        let held = root.dir.open_with(name, &options)?;
        let metadata = held.metadata()?;
        let held = held.into_std();
        if !metadata.is_file() {
            return Err(invalid());
        }
        refuse_source(snapshot, &Handle::from_file(held.try_clone()?)?)?;
        let stamp = InputStamp::from_file(&held, &metadata)?;
        let file = ReviewedFile {
            name: name.to_owned(),
            folder: root.path.clone(),
            held,
            stamp,
        };
        file.verify(&root.dir, name)?;
        Ok(Self { root, file })
    }
}

/// Keeps the approved inode alive so a new file cannot reuse its identity
/// while the question is open.
pub(super) struct ReviewedFile {
    pub(super) name: String,
    folder: PathBuf,
    held: std::fs::File,
    stamp: InputStamp,
}

impl ReviewedFile {
    fn stamp_at(&self, parent: &Dir, name: &str) -> io::Result<InputStamp> {
        let metadata = parent.symlink_metadata(name)?;
        if !metadata.is_file() {
            return Err(io::Error::other(
                "the reviewed destination is no longer a file",
            ));
        }
        InputStamp::from_file(&self.held, &metadata)
    }

    pub(super) fn verify(&self, parent: &Dir, name: &str) -> Result<(), ArchiveError> {
        let current = self
            .stamp_at(parent, name)
            .map_err(|_| ArchiveError::DestinationChanged)?;
        if self.name != name
            || current != self.stamp
            || current.change_time != self.stamp.change_time
        {
            return Err(ArchiveError::DestinationChanged);
        }
        Ok(())
    }

    /// Atomically exchange the approved name with the complete staged copy.
    /// The displaced item stays in the private stage until its identity has
    /// been checked. In particular, a concurrent replacement is never
    /// discarded as if it were the item the user approved.
    pub(super) fn publish(
        &self,
        directory: &Dir,
        name: &str,
        stage: &ReplacementStage,
        staged_file: &File,
        (snapshot, cancel): (&ArchiveSnapshot, &CancellationToken),
        warnings: &mut Vec<String>,
    ) -> Result<(), ArchiveError> {
        stage
            .verify(directory)
            .map_err(|_| ArchiveError::DestinationChanged)?;
        let (scratch, staged) = stage.location(directory);
        let new = Handle::from_file(staged_file.try_clone()?.into_std())?;
        verify_named_file(scratch, staged, &new).map_err(|_| ArchiveError::DestinationChanged)?;
        if let Some(acl) = arcforge_platform_fs::inherited_acl(directory, false)? {
            acl.apply(staged_file)?;
            crate::durable::sync_all(staged_file)?;
        }

        let current =
            ExistingRoot::open(&self.folder).map_err(|_| ArchiveError::DestinationChanged)?;
        if current.identity != super::directory_identity(directory)? {
            return Err(ArchiveError::DestinationChanged);
        }
        refuse_source(snapshot, &Handle::from_file(self.held.try_clone()?)?)?;
        self.verify(directory, name)?;
        cancel.check()?;
        let exchange = || {
            renameat_with(scratch, staged, directory, name, RenameFlags::EXCHANGE)
                .map_err(io::Error::from)
        };
        let exchanged = exchange();
        if verify_named_file(directory, name, &new).is_err() {
            exchanged?;
            return Err(ArchiveError::DestinationChanged);
        }
        // Exchanging names can change ctime. The earlier check included it.
        // The displaced file still has to match the reviewed identity, size
        // and modification time before it can be removed.
        if self.stamp_at(scratch, staged).ok() != Some(self.stamp) {
            if verify_named_file(directory, name, &new).is_ok() {
                let _ = exchange();
            }
            // Normal stage cleanup removes only our staged inode. If the
            // exchange could not be reversed, it leaves the displaced
            // object in the private stage and reports its location.
            return Err(ArchiveError::DestinationChanged);
        }
        if let Err(error) = scratch.remove_file(staged) {
            let path = stage.path();
            warnings.push(format!(
                "The replacement was written, but the original remains at {path:?}: {error}"
            ));
        }
        Ok(())
    }
}

fn refuse_source(snapshot: &ArchiveSnapshot, target: &Handle) -> Result<(), ArchiveError> {
    use std::collections::BTreeSet;

    if snapshot
        .location
        .as_ref()
        .is_some_and(|location| location.is_nested())
    {
        return Err(ArchiveError::Unsupported(
            "use Extract to review a replacement from a nested archive".into(),
        ));
    }
    let mut volumes = BTreeSet::from_iter(snapshot.session.volume_files());
    if let Some(origin) = &snapshot.origin {
        volumes.extend(origin.source.set_files());
    }
    volumes.remove(snapshot.path());
    let refused = || ArchiveError::InvalidDestination("the file belongs to this archive".into());
    if source_identity(snapshot)? == *target {
        return Err(refused());
    }
    for path in volumes {
        let volume = crate::archive::source::identity_at(&path)
            .map_err(|error| crate::archive::source::look_failed(&path, true, error))?;
        if volume == *target {
            return Err(refused());
        }
    }
    Ok(())
}
