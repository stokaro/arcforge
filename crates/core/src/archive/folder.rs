//! The folder of a file the user chose, when only the file may be used.
//!
//! The App Sandbox of macOS gives an application the file the user named in
//! a panel, dropped on it or opened in Finder, and not the folder it is in.
//! Such a folder can be searched but not read: the file is opened, replaced
//! and, after a save panel, created through it by name, and every other
//! name in it is refused. So the Mac App Store variant opens a folder it
//! may not read for searching only, which keeps every check made through
//! the folder's handle, and stages a new file in the folder macOS gives for
//! replacing that one. The other variants open a folder to read it, and
//! report a refusal, unless the process runs in the sandbox and says so with
//! [`assume_files_only`].

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use cap_fs_ext::DirExt as _;
use cap_std::ambient_authority;
use cap_std::fs::Dir;
use same_file::Handle;

use super::ArchiveError;
use super::destination::{DestinationParent, directory_identity, private_directory_builder};
use crate::BuildVariant;

/// Set by [`assume_files_only`].
static PROCESS_FILES_ONLY: AtomicBool = AtomicBool::new(false);

/// Treat the work of this process as the sandboxed variants' from now on:
/// it has the files and folders the user chose, and not the folders they
/// are in. A sandboxed extension of a direct-download app, such as the
/// Shortcuts actions (#73), calls this before any archive work, since its
/// build variant does not say it. It cannot be undone.
pub fn assume_files_only() {
    PROCESS_FILES_ONLY.store(true, Ordering::Relaxed);
}

/// Whether this build, or this process, has the files the user chose and
/// not their folders.
pub(in crate::archive) fn has_files_only() -> bool {
    #[cfg(all(test, target_os = "macos"))]
    if FILES_ONLY.with(std::cell::Cell::get) {
        return true;
    }
    BuildVariant::CURRENT.is_sandboxed() || PROCESS_FILES_ONLY.load(Ordering::Relaxed)
}

/// Whether the App Sandbox refused this. It answers `EPERM`; a folder that
/// its owner closed to this account answers `EACCES`, in every variant.
pub(in crate::archive) fn not_granted(error: &io::Error) -> bool {
    const EPERM: i32 = 1;
    cfg!(target_os = "macos") && error.raw_os_error() == Some(EPERM) && has_files_only()
}

/// Remove the staged file `name` from `stage`. Once such a file is linked
/// under its final name too, the App Sandbox can refuse the removal for a
/// moment; the next try works (#983).
pub(in crate::archive) fn remove_staged(stage: &Dir, name: &Path) -> io::Result<()> {
    #[cfg(all(test, target_os = "linux"))]
    if in_use::hide(stage, name)? {
        return Ok(());
    }
    let mut tries = 1;
    loop {
        match stage.remove_file(name) {
            Err(error) if not_granted(&error) && tries < 5 => tries += 1,
            result => return result,
        }
    }
}

/// Every private folder a test makes is on a volume that treats a removed
/// file as macOS treats one on NFS: while this process has the file open,
/// through whichever of its names, the file stays in its folder under a
/// hidden name, and goes when the last handle to it is closed (#1063).
#[cfg(all(test, target_os = "linux"))]
mod in_use {
    use super::*;
    use cap_std::fs::MetadataExt as _;

    const HIDDEN: &str = ".nfs.test-";

    fn is_open(device: u64, inode: u64) -> bool {
        std::fs::read_dir("/proc/self/fd").is_ok_and(|handles| {
            handles.flatten().any(|handle| {
                std::fs::metadata(handle.path()).is_ok_and(|open| {
                    use std::os::unix::fs::MetadataExt as _;
                    (open.dev(), open.ino()) == (device, inode)
                })
            })
        })
    }

    /// Hide the file `name` if it is open. Returns whether it was.
    pub(super) fn hide(stage: &Dir, name: &Path) -> io::Result<bool> {
        let metadata = stage.symlink_metadata(name)?;
        let open = is_open(metadata.dev(), metadata.ino());
        if open {
            let hidden = format!("{HIDDEN}{}", metadata.ino());
            stage.rename(name, stage, hidden)?;
        }
        Ok(open)
    }

    /// Remove the hidden files that are closed by now.
    pub(super) fn close(stage: &Dir) {
        for entry in stage.entries().into_iter().flatten().flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with(HIDDEN)
                && let Ok(metadata) = stage.symlink_metadata(&name)
                && !is_open(metadata.dev(), metadata.ino())
            {
                let _ = stage.remove_file(&name);
            }
        }
    }
}

/// What a client of a network volume calls a file that was removed while it
/// was open: NFS on Linux and macOS, libfuse, and SMB on Linux.
const REMOVED_WHILE_OPEN: [&str; 3] = [".nfs", ".fuse_hidden", ".smb"];

/// Whether nothing is in the private folder `stage`, as far as it can be
/// read.
pub(in crate::archive) fn is_empty(stage: &Dir) -> bool {
    #[cfg(all(test, target_os = "linux"))]
    in_use::close(stage);
    stage
        .entries()
        .map_or(true, |mut entries| entries.next().is_none())
}

/// Wait a moment for the files that were removed while they were open, now
/// that the last handle to them is closed. A FUSE server hears of a closed
/// file after `close` returned.
pub(in crate::archive) fn wait_until_empty(stage: &Dir) {
    for _ in 0..50 {
        if is_empty(stage) || !holds_only_removed(stage) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn holds_only_removed(stage: &Dir) -> bool {
    stage.entries().is_ok_and(|mut entries| {
        entries.all(|entry| {
            entry.is_ok_and(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                REMOVED_WHILE_OPEN
                    .iter()
                    .any(|prefix| name.starts_with(prefix))
            })
        })
    })
}

/// Remove the private folder `leaf` from `parent` once its files are
/// removed and closed. A folder that holds something else stays.
pub(in crate::archive) fn remove_stage(parent: &Dir, leaf: &Path) {
    let mut removed = parent.remove_dir(leaf);
    if let Err(error) = &removed
        && error.kind() == io::ErrorKind::DirectoryNotEmpty
        && let Ok(stage) = parent.open_dir_nofollow(leaf)
    {
        wait_until_empty(&stage);
        drop(stage);
        removed = parent.remove_dir(leaf);
    }
    #[cfg(test)]
    if let Err(error) = &removed
        && !std::thread::panicking()
    {
        panic!("the private folder {} stays: {error}", leaf.display());
    }
    let _ = removed;
}

/// Open the folder at `path` to use files in it by name. In the App
/// Sandbox that may be all the result can do: listing it, or using a file
/// the user did not choose, is refused.
pub(in crate::archive) fn open(path: &Path) -> io::Result<Dir> {
    match Dir::open_ambient_dir(path, ambient_authority()) {
        #[cfg(target_os = "macos")]
        Err(error) if not_granted(&error) => open_to_search(path),
        result => result,
    }
}

#[cfg(target_os = "macos")]
fn open_to_search(path: &Path) -> io::Result<Dir> {
    use std::os::unix::fs::OpenOptionsExt as _;
    // sys/fcntl.h: O_EXEC | O_DIRECTORY.
    const O_SEARCH: i32 = 0x4000_0000 | 0x0010_0000;
    let folder = std::fs::File::options()
        .read(true)
        .custom_flags(O_SEARCH)
        .open(path)?;
    Ok(Dir::from_std_file(folder))
}

/// Whether the sandbox lets this process write the destination itself. Asked
/// before the new version is written, which can take long.
#[cfg(target_os = "macos")]
fn may_write(target: &DestinationParent) -> bool {
    use rustix::io::Errno;
    match rustix::fs::accessat(
        &target.parent,
        target.leaf.as_os_str(),
        rustix::fs::Access::WRITE_OK,
        rustix::fs::AtFlags::empty(),
    ) {
        Err(Errno::PERM) => false,
        // The sandbox says nothing about a name that is not there, so the
        // file is made and removed again.
        Err(Errno::NOENT) => {
            let mut options = cap_std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            match target.parent.open_with(&target.leaf, &options) {
                Ok(_) => target.parent.remove_file(&target.leaf).is_ok(),
                Err(error) => !not_granted(&error),
            }
        }
        _ => true,
    }
}

/// Whether this process may create or replace the file at `path`, with its
/// folder or without. What else is wrong with the path is for the save to
/// say.
#[cfg(target_os = "macos")]
pub(crate) fn may_save(path: &Path) -> bool {
    DestinationParent::open_file(path, "choose a file name").map_or(true, |target| {
        let folder = rustix::fs::access(&target.parent_path, rustix::fs::Access::WRITE_OK);
        folder.is_ok() || may_write(&target)
    })
}

/// The error for an operation that needs the folder at `path` itself.
pub(in crate::archive) fn needed(path: &Path) -> ArchiveError {
    ArchiveError::FolderNotGranted {
        folder: path.to_string_lossy().into_owned(),
        native: Box::new(path.to_owned()),
    }
}

/// The folder that holds the stage of a new file: the one the file is for,
/// or, where that takes no stage, one that macOS makes on the same volume
/// for replacing the file. Dropping the second kind removes it once it is
/// empty, so a stage that is kept keeps it.
pub(in crate::archive) struct StageHome {
    elsewhere: Option<ReplacementFolder>,
}

impl StageHome {
    /// Make the folder `stage` for a new version of `target`.
    pub fn create(target: &DestinationParent, stage: &Path) -> Result<Self, ArchiveError> {
        let make = |folder: &Dir| folder.create_dir_with(stage, &private_directory_builder());
        match make(&target.parent) {
            Ok(()) => Ok(Self { elsewhere: None }),
            Err(error) if not_granted(&error) => {
                let folder = ReplacementFolder::new(target)?;
                make(&folder.dir)?;
                Ok(Self {
                    elsewhere: Some(folder),
                })
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Whether the stage is not in the folder the file is for.
    pub fn is_elsewhere(&self) -> bool {
        self.elsewhere.is_some()
    }

    /// The folder, open, and its path.
    pub fn folder<'a>(&'a self, target: &'a DestinationParent) -> (&'a Dir, &'a Path) {
        match &self.elsewhere {
            Some(folder) => (&folder.dir, &folder.path),
            None => (&target.parent, &target.parent_path),
        }
    }

    /// Check that the stage and the folder of the destination are still the
    /// ones the operation began with.
    pub fn verify(
        &self,
        target: &DestinationParent,
        stage: &Path,
        identity: &Handle,
    ) -> Result<(), ArchiveError> {
        target.verify_parent()?;
        if let Some(folder) = &self.elsewhere {
            folder.verify()?;
        }
        let current = self
            .folder(target)
            .0
            .open_dir_nofollow(stage)
            .map_err(|_| ArchiveError::DestinationChanged)?;
        if directory_identity(&current)? != *identity {
            return Err(ArchiveError::DestinationChanged);
        }
        Ok(())
    }
}

/// A folder that macOS made for replacing one file. Dropping it removes it
/// once it is empty.
pub(in crate::archive) struct ReplacementFolder {
    dir: Dir,
    path: PathBuf,
    identity: Handle,
}

impl ReplacementFolder {
    /// Fails with [`needed`] where macOS has no such folder on the volume of
    /// `target`: a file cannot be renamed into place from another one.
    pub fn new(target: &DestinationParent) -> Result<Self, ArchiveError> {
        #[cfg(target_os = "macos")]
        {
            use cap_std::fs::MetadataExt as _;
            if !may_write(target) {
                return Err(needed(&target.parent_path));
            }
            let path = arcforge_platform_fs::replacement_folder(&target.path)
                .map_err(|_| needed(&target.parent_path))?;
            #[cfg(test)]
            MADE.with_borrow_mut(|made| made.push(path.clone()));
            let dir = Dir::open_ambient_dir(&path, ambient_authority())?;
            let folder = Self {
                identity: directory_identity(&dir)?,
                dir,
                path,
            };
            if folder.dir.dir_metadata()?.dev() != target.parent.dir_metadata()?.dev() {
                return Err(needed(&target.parent_path));
            }
            Ok(folder)
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(needed(&target.parent_path))
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Check that the path still names this folder.
    fn verify(&self) -> Result<(), ArchiveError> {
        let current = Dir::open_ambient_dir(&self.path, ambient_authority())
            .map_err(|_| ArchiveError::DestinationChanged)?;
        if directory_identity(&current)? != self.identity {
            return Err(ArchiveError::DestinationChanged);
        }
        Ok(())
    }
}

impl Drop for ReplacementFolder {
    fn drop(&mut self) {
        // Only an empty folder goes.
        let _ = std::fs::remove_dir(&self.path);
    }
}

#[cfg(all(test, target_os = "macos"))]
thread_local! {
    static FILES_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The replacement folders this thread asked macOS for. macOS does not
    /// let a program list the folder they are in.
    pub(in crate::archive) static MADE: std::cell::RefCell<Vec<PathBuf>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Treat this thread's work as a sandboxed variant's until the guard is
/// dropped. It refuses nothing by itself.
#[cfg(all(test, target_os = "macos"))]
pub(in crate::archive) fn files_only() -> FilesOnly {
    FILES_ONLY.with(|only| only.set(true));
    FilesOnly
}

#[cfg(all(test, target_os = "macos"))]
pub(in crate::archive) struct FilesOnly;

#[cfg(all(test, target_os = "macos"))]
impl Drop for FilesOnly {
    fn drop(&mut self) {
        FILES_ONLY.with(|only| only.set(false));
    }
}
