//! Giving a verified staged file its name in the destination folder
//! without ever replacing a file there.
//!
//! An exclusive hard link comes first: the file appears under its name
//! complete or not at all, and the stage keeps it until the stage is
//! dropped. FAT and exFAT have no hard links. Linux and Windows still
//! rename a file there without replacing one (`RENAME_NOREPLACE`, and a
//! rename through the file's handle without `ReplaceIfExists`), which is
//! as atomic. macOS has neither on FAT and exFAT, so the file is copied
//! into a file created exclusively under its name, synced, read back and
//! compared with the staged file before it counts, and a copy that fails
//! is removed again. The copy needs the file's size free a second time;
//! the staged file is removed as soon as its copy is confirmed.
//!
//! A file's identity is compared only while the file is held: by the
//! stage's own name for a hard link, by an open handle otherwise. A file
//! system gives a freed inode number to the next new file at once, so a
//! name that no longer holds the published file could otherwise pass for
//! it, and undoing the publication would remove another program's file.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::OpenOptions;
use sha2::{Digest, Sha256};

use super::super::super::ArchiveError;
use super::super::super::free_space::{check_needed, volume_space};
use super::super::super::source::FileKey;
use super::{StagingZip, open_regular_nofollow};

/// How a staged file got its name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::archive) enum Placement {
    /// An exclusive hard link to the staged file.
    Linked,
    /// An exclusive rename of the staged file, where hard links are not
    /// supported.
    Renamed,
    /// A verified copy in a file created exclusively, where neither is.
    Copied,
}

/// A file given its name: how, its identity under that name, and what
/// keeps that identity from passing to another file while the
/// publication can still be undone.
#[derive(Debug)]
pub(in crate::archive) struct Published {
    pub(in crate::archive) placement: Placement,
    pub(in crate::archive) key: FileKey,
    pin: Pin,
}

#[derive(Debug)]
enum Pin {
    /// The stage's own name for a linked file, which holds it until the
    /// stage is dropped.
    Staged(PathBuf),
    /// An open handle to a file moved out of the stage, or to a copy.
    Open(File),
    /// Nothing holds the file, so it is never removed again.
    Released,
}

impl Published {
    /// Whether this publication holds an open handle.
    pub(in crate::archive) fn holds_handle(&self) -> bool {
        matches!(self.pin, Pin::Open(_))
    }

    /// Close the handle, if any: the file is then left where it is should
    /// the publication be undone.
    pub(in crate::archive) fn release(&mut self) {
        if self.holds_handle() {
            self.pin = Pin::Released;
        }
    }
}

const CHUNK: usize = 1 << 20;

impl StagingZip<'_> {
    /// Give the staged file `name`, whose identity is `staged`, the name
    /// `leaf` in the destination folder, never replacing a file there.
    pub(super) fn place(
        &self,
        name: &Path,
        leaf: &Path,
        staged: FileKey,
    ) -> Result<Published, ArchiveError> {
        // Held while the name is checked against it.
        let mut source = open_regular_nofollow(&self.directory, name)?;
        if FileKey::of(&source)? != staged {
            return Err(ArchiveError::DestinationChanged);
        }
        match self.link(name, leaf) {
            Ok(()) if self.names(leaf, &source) => {
                return Ok(Published {
                    placement: Placement::Linked,
                    key: staged,
                    pin: Pin::Staged(name.to_owned()),
                });
            }
            Ok(()) => return Err(ArchiveError::DestinationChanged),
            Err(error) if !links_unsupported(&error) => {
                return self.unconfirmed(name, leaf, source, Placement::Linked, &error);
            }
            Err(_) => {}
        }
        match self.rename_exclusive(name, leaf, staged) {
            Ok(()) => {
                self.forget(name);
                if self.names(leaf, &source) {
                    return Ok(Published {
                        placement: Placement::Renamed,
                        // Windows gives a renamed FAT file a new file ID.
                        key: FileKey::of(&source)?,
                        pin: Pin::Open(source),
                    });
                }
                return Err(ArchiveError::DestinationChanged);
            }
            Err(RenameError::Io(error)) if !exclusive_rename_unsupported(&error) => {
                return self.unconfirmed(name, leaf, source, Placement::Renamed, &error);
            }
            Err(RenameError::Archive(error)) => return Err(error),
            Err(RenameError::Io(_)) => {}
        }
        let published = self.copy_exclusive(&mut source, leaf)?;
        drop(source);
        // The confirmed copy holds the bytes; the staged file only takes
        // the space a next copy may need.
        if self.directory.remove_file(name).is_ok() {
            self.forget(name);
        }
        Ok(published)
    }

    /// Remove a file [`Self::publish_named`] published, while `leaf` still
    /// names it. Returns whether it was removed.
    pub(in crate::archive) fn unpublish_named(&self, leaf: &Path, published: &Published) -> bool {
        let staged;
        let held = match &published.pin {
            Pin::Open(file) => file,
            Pin::Staged(name) => match open_regular_nofollow(&self.directory, name) {
                Ok(file) => {
                    staged = file;
                    &staged
                }
                Err(_) => return false,
            },
            Pin::Released => return false,
        };
        self.names(leaf, held) && self.cleanup.target.parent.remove_file(leaf).is_ok()
    }

    /// Whether `leaf` in the destination folder names the file `held`,
    /// which is open, so its identity is still its own.
    fn names(&self, leaf: &Path, held: &File) -> bool {
        open_regular_nofollow(&self.cleanup.target.parent, leaf)
            .map_err(ArchiveError::from)
            .and_then(|by_name| Ok(FileKey::of(&by_name)? == FileKey::of(held)?))
            .unwrap_or(false)
    }

    fn link(&self, name: &Path, leaf: &Path) -> io::Result<()> {
        #[cfg(test)]
        if test_file_system::lacks() != test_file_system::Lacks::Nothing {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "test file system without hard links",
            ));
        }
        let target = self.cleanup.target;
        let linked = self.directory.hard_link(name, &target.parent, leaf);
        #[cfg(test)]
        let linked = linked.and_then(|()| {
            if super::LINK_REPLY_LOST.with(std::cell::Cell::take) {
                Err(io::Error::other("injected lost hard-link reply"))
            } else {
                Ok(())
            }
        });
        linked
    }

    /// Rename the staged file to `leaf` unless a file has that name.
    fn rename_exclusive(
        &self,
        name: &Path,
        leaf: &Path,
        staged: FileKey,
    ) -> Result<(), RenameError> {
        #[cfg(test)]
        if test_file_system::lacks() == test_file_system::Lacks::HardLinksAndExclusiveRename {
            return Err(RenameError::Io(io::Error::new(
                io::ErrorKind::Unsupported,
                "test file system without an exclusive rename",
            )));
        }
        let target = self.cleanup.target;
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            rustix::fs::renameat_with(
                &self.directory,
                name,
                &target.parent,
                leaf,
                rustix::fs::RenameFlags::NOREPLACE,
            )
            .map_err(|error| RenameError::Io(io::Error::from(error)))?;
            let _ = staged;
            Ok(())
        }
        #[cfg(windows)]
        {
            use cap_std::fs::OpenOptionsExt;
            let mut options = OpenOptions::new();
            options
                .access_mode(arcforge_platform_fs::PUBLICATION_ACCESS)
                .follow(FollowSymlinks::No);
            let file = self
                .directory
                .open_with(name, &options)
                .map_err(RenameError::Io)?
                .into_std();
            if FileKey::of(&file).map_err(RenameError::Archive)? != staged {
                return Err(RenameError::Archive(ArchiveError::DestinationChanged));
            }
            arcforge_platform_fs::publish_open_file(&file, &target.parent, leaf.as_os_str())
                .map_err(RenameError::Io)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        {
            let _ = (target, name, leaf, staged);
            Err(RenameError::Io(io::Error::new(
                io::ErrorKind::Unsupported,
                "no exclusive rename on this system",
            )))
        }
    }

    /// A link or rename that reported an error may still have taken
    /// effect, as when a network file system loses the reply.
    fn unconfirmed(
        &self,
        name: &Path,
        leaf: &Path,
        source: File,
        placement: Placement,
        error: &io::Error,
    ) -> Result<Published, ArchiveError> {
        if self.names(leaf, &source) {
            let key = FileKey::of(&source)?;
            let pin = if placement == Placement::Renamed {
                self.forget(name);
                Pin::Open(source)
            } else {
                Pin::Staged(name.to_owned())
            };
            return Ok(Published {
                placement,
                key,
                pin,
            });
        }
        if error.kind() == io::ErrorKind::AlreadyExists {
            return Err(self.exists(leaf));
        }
        let how = match placement {
            Placement::Linked => "an exclusive hard link",
            Placement::Renamed => "an exclusive rename",
            Placement::Copied => "an exclusive copy",
        };
        Err(ArchiveError::Io(format!(
            "could not publish “{}” using {how}: {error}",
            leaf.display()
        )))
    }

    /// Copy the staged file, open as `source`, into a file created
    /// exclusively as `leaf`.
    fn copy_exclusive(&self, source: &mut File, leaf: &Path) -> Result<Published, ArchiveError> {
        let target = self.cleanup.target;
        let length = source.metadata()?.len();
        check_needed(volume_space(&*source), length)?;
        let mut options = OpenOptions::new();
        options
            .read(true)
            .write(true)
            .create_new(true)
            .follow(FollowSymlinks::No);
        #[cfg(unix)]
        {
            use cap_std::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let copy = match target.parent.open_with(leaf, &options) {
            Ok(file) => file.into_std(),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(self.exists(leaf));
            }
            Err(error) => {
                return Err(ArchiveError::Io(format!(
                    "could not create “{}” for a copy of the new file: {error}",
                    leaf.display()
                )));
            }
        };
        match self.fill_copy(source, &copy, leaf, length) {
            Ok(key) => Ok(Published {
                placement: Placement::Copied,
                key,
                pin: Pin::Open(copy),
            }),
            Err(error) => {
                if self.names(leaf, &copy) {
                    let _ = target.parent.remove_file(leaf);
                }
                Err(error)
            }
        }
    }

    /// Copy `source` into `copy`, then read the copy back through its
    /// name: its identity, length and SHA-256 must be what was written.
    fn fill_copy(
        &self,
        source: &mut File,
        copy: &File,
        leaf: &Path,
        length: u64,
    ) -> Result<FileKey, ArchiveError> {
        // A self-extracting archive stays a program its owner can run, and
        // content from a downloaded archive keeps its mark.
        #[cfg(unix)]
        copy.set_permissions(source.metadata()?.permissions())?;
        super::super::file_metadata::carry_to_copy(source, copy)?;
        let mut buffer = vec![0_u8; CHUNK];
        let mut writer = copy;
        let (written, written_length) =
            digest(source, &mut buffer, |bytes| writer.write_all(bytes))?;
        crate::durable::sync_all(copy)?;
        // Taken after writing: FAT on macOS numbers an empty file
        // provisionally and gives it its own number with its first data.
        let key = FileKey::of(copy)?;
        let mut by_name = open_regular_nofollow(&self.cleanup.target.parent, leaf)?;
        if FileKey::of(&by_name)? != key {
            return Err(ArchiveError::DestinationChanged);
        }
        let (read, read_length) = digest(&mut by_name, &mut buffer, |_| Ok(()))?;
        if written_length != length || read_length != length || read != written {
            return Err(ArchiveError::Io(format!(
                "the copy of the new file published as “{}” does not read back as it was written",
                leaf.display()
            )));
        }
        Ok(key)
    }

    fn exists(&self, leaf: &Path) -> ArchiveError {
        ArchiveError::DestinationExists(
            self.cleanup
                .target
                .parent_path
                .join(leaf)
                .to_string_lossy()
                .into_owned(),
        )
    }
}

enum RenameError {
    Io(io::Error),
    #[cfg_attr(
        not(windows),
        expect(
            dead_code,
            reason = "only Windows checks the file it renames through its handle"
        )
    )]
    Archive(ArchiveError),
}

/// Read `file` to its end, giving each chunk to `each`; its SHA-256 and
/// length.
fn digest(
    file: &mut File,
    buffer: &mut [u8],
    mut each: impl FnMut(&[u8]) -> io::Result<()>,
) -> Result<([u8; 32], u64), ArchiveError> {
    let mut hash = Sha256::new();
    let mut length = 0_u64;
    loop {
        let count = file.read(buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
        each(&buffer[..count])?;
        length += count as u64;
    }
    Ok((hash.finalize().into(), length))
}

/// The file system has no hard links: `ENOTSUP` on macOS's FAT and exFAT,
/// `EPERM` from Linux's vfat and exfat, and on Windows FAT the errors for a
/// function the volume does not have.
fn links_unsupported(error: &io::Error) -> bool {
    let code = error.raw_os_error();
    error.kind() == io::ErrorKind::Unsupported
        // EPERM
        || (cfg!(target_os = "linux") && code == Some(1))
        // ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED, ERROR_CALL_NOT_IMPLEMENTED
        || (cfg!(windows) && matches!(code, Some(1 | 50 | 120)))
}

/// The file system cannot rename without replacing: `ENOTSUP` on macOS's
/// FAT and exFAT, `EINVAL` on a Linux file system without
/// `RENAME_NOREPLACE`.
fn exclusive_rename_unsupported(error: &io::Error) -> bool {
    let code = error.raw_os_error();
    error.kind() == io::ErrorKind::Unsupported
        // EINVAL
        || (cfg!(target_os = "linux") && code == Some(22))
        || (cfg!(windows) && matches!(code, Some(1 | 50 | 120)))
}

/// Tests make the destination's file system lack hard links, or hard links
/// and an exclusive rename, on one thread with [`test_file_system::lack`],
/// or for a whole run with `ARCFORGE_TEST_PUBLICATION=rename` or `copy`.
#[cfg(test)]
pub(in crate::archive) mod test_file_system {
    use std::cell::Cell;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(in crate::archive) enum Lacks {
        Nothing,
        HardLinks,
        HardLinksAndExclusiveRename,
    }

    thread_local! {
        static LACKS: Cell<Option<Lacks>> = const { Cell::new(None) };
    }

    /// What this thread's publications lack until the guard is dropped.
    pub(in crate::archive) fn lack(lacks: Lacks) -> Guard {
        LACKS.with(|slot| slot.set(Some(lacks)));
        Guard
    }

    pub(in crate::archive) struct Guard;

    impl Drop for Guard {
        fn drop(&mut self) {
            LACKS.with(|slot| slot.set(None));
        }
    }

    pub(super) fn lacks() -> Lacks {
        LACKS.with(Cell::get).unwrap_or_else(|| {
            match std::env::var("ARCFORGE_TEST_PUBLICATION").as_deref() {
                Ok("rename") => Lacks::HardLinks,
                Ok("copy") => Lacks::HardLinksAndExclusiveRename,
                _ => Lacks::Nothing,
            }
        })
    }
}
