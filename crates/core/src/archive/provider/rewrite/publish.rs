//! Giving a verified staged file its name in the destination folder
//! without ever replacing a file there.
//!
//! An exclusive hard link comes first: the file appears under its name
//! complete or not at all, and the stage keeps it until the stage is
//! dropped. FAT and exFAT have no hard links. Linux and Windows still
//! rename a file there without replacing one (`RENAME_NOREPLACE`, and a
//! rename through the file's handle without `ReplaceIfExists`), which is
//! as atomic. macOS has neither on FAT and exFAT, and FreeBSD has no such
//! rename before 15.1. There an empty
//! placeholder is created exclusively under the name, and the staged file
//! is renamed over it once the name is checked, through handles, to still
//! be that placeholder. The name is always empty or complete, the rename
//! takes no time and no second copy of the file is needed. Between that
//! check and the rename another program could put its own file under the
//! name, which the rename would replace; the window is one system call
//! wide.
//!
//! The placeholder is the way for sshfs, too. It has hard links, but libfuse
//! gives each name of a file an inode number of its own, so nothing would
//! tell the new name from another file's (#1138). The server creates the
//! placeholder only if nothing has the name, whichever computer put it there.
//! But when another computer replaces the placeholder in that window, sshfs
//! goes on to show the empty file for a while, and it is not noticed.
//!
//! A file's identity is compared only while the file is held: by the
//! stage's own name for a hard link, by an open handle otherwise. A file
//! system gives a freed inode number to the next new file at once, so a
//! name that no longer holds the published file could otherwise pass for
//! it, and undoing the publication would remove another program's file.
//! Where more files are published than handles may be open, the others are
//! recognized by their length, time and data ([`Likeness`]).

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};

use super::super::super::ArchiveError;
use super::super::super::destination::DestinationParent;
use super::super::super::folder;
use super::super::super::source::FileKey;
use super::super::super::stamp::{FileMark, Identities, Likeness};
#[cfg(test)]
use super::super::super::temporary::crash;
use super::super::file_metadata::CarriedMark;
use super::{StagingZip, open_regular_nofollow};

/// How a staged file got its name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::archive) enum Placement {
    /// An exclusive hard link to the staged file.
    Linked,
    /// An exclusive rename of the staged file, where hard links are not
    /// supported or cannot be told from another file.
    Renamed,
    /// A rename over an empty placeholder created exclusively under the
    /// name, where neither is.
    OverPlaceholder,
}

/// A file given its name: how, and what keeps its identity from passing to
/// another file while the publication can still be undone.
#[derive(Debug)]
pub(in crate::archive) struct Published {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "tests check how each file was published")
    )]
    pub(in crate::archive) placement: Placement,
    pin: Pin,
}

#[derive(Debug)]
enum Pin {
    /// The stage's own name for a linked file, which holds it until the
    /// stage is dropped.
    Staged(PathBuf),
    /// An open handle to a file moved out of the stage.
    Open(File),
    /// Nothing holds the file. It is removed again only if it is still the
    /// one that was published, by its data.
    Known(Likeness),
    /// Nothing holds the file and nothing tells it from another one, so it
    /// is never removed again.
    Released,
}

impl Published {
    /// Whether this publication holds an open handle.
    pub(in crate::archive) fn holds_handle(&self) -> bool {
        matches!(self.pin, Pin::Open(_))
    }

    /// Close the handle, if any, and keep what recognizes the file should
    /// the publication be undone.
    pub(in crate::archive) fn release(&mut self) {
        if let Pin::Open(file) = &self.pin {
            self.pin = Likeness::of(file).map_or(Pin::Released, Pin::Known);
        }
    }
}

impl StagingZip<'_> {
    /// Give the staged file `name`, which `staged` recognizes, the name
    /// `leaf` in the destination folder, never replacing a file there.
    pub(super) fn place(
        &self,
        name: &Path,
        leaf: &Path,
        staged: &FileMark,
    ) -> Result<Published, ArchiveError> {
        #[cfg(test)]
        BEFORE_PLACE.with_borrow_mut(|hook| {
            if let Some(hook) = hook {
                hook(&self.cleanup.target.parent_path.join(leaf));
            }
        });
        // Held while the name is checked against it.
        let source = open_regular_nofollow(&self.directory, name)?;
        if !staged.is(&source)? {
            return Err(ArchiveError::DestinationChanged);
        }
        // It keeps this one while `source` is open.
        let staged = FileKey::of(&source)?;
        let mark = CarriedMark::of(&source)?;
        match self.link(name, leaf, staged) {
            Ok(()) if self.names(leaf, &source) => {
                self.linked_as(name, leaf);
                #[cfg(test)]
                crash::point(crash::Step::Placed)?;
                #[cfg(test)]
                if let Some(intrude) = INTRUDE_AFTER_LINK.with(std::cell::Cell::take) {
                    intrude(&self.cleanup.target.parent_path.join(leaf));
                }
                return Ok(Published {
                    placement: Placement::Linked,
                    pin: Pin::Staged(name.to_owned()),
                });
            }
            Ok(()) => return Err(ArchiveError::DestinationChanged),
            Err(error) if !links_unsupported(&error) => {
                return self.unconfirmed(name, leaf, source, Placement::Linked, &error);
            }
            Err(_) => {}
        }
        match rename_exclusive(&self.directory, name, self.cleanup.target, leaf, staged) {
            Ok(()) => {
                self.forget(name);
                #[cfg(test)]
                crash::point(crash::Step::Placed)?;
                if self.names(leaf, &source) {
                    self.carry(&mark, leaf, &source)?;
                    return Ok(Published {
                        placement: Placement::Renamed,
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
        rename_over_placeholder(&self.directory, name, &source, self.cleanup.target, leaf)?;
        self.forget(name);
        #[cfg(test)]
        crash::point(crash::Step::Placed)?;
        self.carry(&mark, leaf, &source)?;
        Ok(Published {
            placement: Placement::OverPlaceholder,
            pin: Pin::Open(source),
        })
    }

    /// Keep the download mark of the file published as `leaf`, or take the
    /// file away again.
    fn carry(&self, mark: &CarriedMark, leaf: &Path, source: &File) -> Result<(), ArchiveError> {
        mark.restore(source).map_err(|error| {
            if self.names(leaf, source) {
                let _ = self.cleanup.target.parent.remove_file(leaf);
            }
            ArchiveError::Io(format!(
                "could not keep the download mark of “{}”: {error}",
                leaf.display()
            ))
        })
    }

    /// Remove a file [`Self::publish_named`] published, while `leaf` still
    /// names it. Returns whether it was removed.
    pub(in crate::archive) fn unpublish_named(&self, leaf: &Path, published: &Published) -> bool {
        let opened;
        let held = match &published.pin {
            Pin::Open(file) => file,
            Pin::Staged(name) => match open_regular_nofollow(&self.directory, name) {
                Ok(file) => {
                    opened = file;
                    &opened
                }
                Err(_) => return false,
            },
            // Held from the comparison on, so that the name is checked to be
            // that file's when it is removed.
            Pin::Known(likeness) => {
                match open_regular_nofollow(&self.cleanup.target.parent, leaf) {
                    Ok(file) if likeness.is(&file) => {
                        opened = file;
                        &opened
                    }
                    _ => return false,
                }
            }
            Pin::Released => return false,
        };
        let removed =
            self.names(leaf, held) && self.cleanup.target.parent.remove_file(leaf).is_ok();
        if removed && let Pin::Staged(name) = &published.pin {
            self.unlinked(name);
        }
        removed
    }

    /// Whether `leaf` in the destination folder names the file `held`,
    /// which is open, so its identity is still its own.
    fn names(&self, leaf: &Path, held: &File) -> bool {
        names(&self.cleanup.target.parent, leaf, held)
    }

    fn link(&self, name: &Path, leaf: &Path, staged: FileKey) -> io::Result<()> {
        #[cfg(test)]
        if test_file_system::refuses_links() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "test file system without hard links",
            ));
        }
        if !names_share_identity(staged) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        // A link would leave the file its place in the container, with the
        // attribute macOS puts on everything there.
        if self.cleanup.home.is_elsewhere() {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let target = self.cleanup.target;
        #[cfg(test)]
        if let Some(other) = super::LINK_FAILURE.with(std::cell::Cell::take) {
            if let Some(bytes) = other {
                std::fs::write(target.parent_path.join(leaf), bytes)?;
            }
            return Err(io::Error::other("injected link failure"));
        }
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
            let pin = if placement == Placement::Renamed {
                self.forget(name);
                Pin::Open(source)
            } else {
                self.linked_as(name, leaf);
                Pin::Staged(name.to_owned())
            };
            return Ok(Published { placement, pin });
        }
        if error.kind() == io::ErrorKind::AlreadyExists {
            return Err(self.exists(leaf));
        }
        let how = match placement {
            Placement::Linked => "an exclusive hard link",
            Placement::Renamed => "an exclusive rename",
            Placement::OverPlaceholder => "a rename over a placeholder",
        };
        Err(ArchiveError::Io(format!(
            "could not publish “{}” using {how}: {error}",
            leaf.display()
        )))
    }

    fn exists(&self, leaf: &Path) -> ArchiveError {
        exists(self.cleanup.target, leaf)
    }
}

/// Give the complete file `name` in `stage`, open as `source`, the name of
/// `target` without ever replacing a file there, for a file that needs no
/// document: a list or a profile. Its staging name stays after a hard link,
/// for the caller to remove.
pub(in crate::archive) fn place_new(
    stage: &Dir,
    name: &Path,
    source: &File,
    target: &DestinationParent,
) -> Result<(), ArchiveError> {
    #[cfg(test)]
    let lacking = test_file_system::refuses_links();
    #[cfg(not(test))]
    let lacking = false;
    let linked = if lacking || !names_share_identity(FileKey::of(source)?) {
        Err(io::ErrorKind::Unsupported.into())
    } else {
        stage.hard_link(name, &target.parent, &target.leaf)
    };
    match linked {
        Ok(()) => Ok(()),
        Err(error) if links_unsupported(&error) => move_new(stage, name, source, target),
        Err(error) => unconfirmed_new(source, target, &error),
    }
}

/// Rename the complete file `name` in `stage`, open as `source`, to
/// `target` without ever replacing a file there: exclusively, or over an
/// empty placeholder where the file system cannot refuse an existing name.
pub(in crate::archive) fn move_new(
    stage: &Dir,
    name: &Path,
    source: &File,
    target: &DestinationParent,
) -> Result<(), ArchiveError> {
    let leaf = Path::new(&target.leaf);
    match rename_exclusive(stage, name, target, leaf, FileKey::of(source)?) {
        Ok(()) => Ok(()),
        Err(RenameError::Io(error)) if exclusive_rename_unsupported(&error) => {
            rename_over_placeholder(stage, name, source, target, leaf)
        }
        Err(RenameError::Io(error)) => unconfirmed_new(source, target, &error),
        Err(RenameError::Archive(error)) => Err(error),
    }
}

/// A link or rename that reported `error` may still have taken effect.
fn unconfirmed_new(
    source: &File,
    target: &DestinationParent,
    error: &io::Error,
) -> Result<(), ArchiveError> {
    let leaf = Path::new(&target.leaf);
    if names(&target.parent, leaf, source) {
        Ok(())
    } else if error.kind() == io::ErrorKind::AlreadyExists {
        Err(exists(target, leaf))
    } else {
        Err(ArchiveError::Io(format!(
            "could not give the complete file the name “{}”: {error}",
            leaf.display()
        )))
    }
}

/// Rename `name` in `stage`, the file `staged`, to `leaf` in `target`'s
/// folder unless something has that name.
fn rename_exclusive(
    stage: &Dir,
    name: &Path,
    target: &DestinationParent,
    leaf: &Path,
    staged: FileKey,
) -> Result<(), RenameError> {
    #[cfg(test)]
    if test_file_system::refuses_renames() {
        return Err(RenameError::Io(io::Error::new(
            io::ErrorKind::Unsupported,
            "test file system without an exclusive rename",
        )));
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        rustix::fs::renameat_with(
            stage,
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
        let file = stage
            .open_with(name, &options)
            .map_err(RenameError::Io)?
            .into_std();
        if FileKey::of(&file).map_err(RenameError::Archive)? != staged {
            return Err(RenameError::Archive(ArchiveError::DestinationChanged));
        }
        arcforge_platform_fs::publish_open_file(&file, &target.parent, leaf.as_os_str())
            .map_err(RenameError::Io)
    }
    #[cfg(target_os = "freebsd")]
    {
        let _ = staged;
        arcforge_platform_fs::rename_exclusive(stage, name, &target.parent, leaf)
            .map_err(RenameError::Io)
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "freebsd",
        windows
    )))]
    {
        let _ = (stage, target, name, leaf, staged);
        Err(RenameError::Io(io::Error::new(
            io::ErrorKind::Unsupported,
            "no exclusive rename on this system",
        )))
    }
}

/// Give the staged file `name` in `stage`, open as `source`, the name
/// `leaf` in `target`'s folder, for a file system that can neither link
/// nor rename without replacing: rename it over an empty placeholder
/// created exclusively under the name, once the name is checked to still
/// be that placeholder. A placeholder the rename did not replace is
/// removed while the name still names it.
fn rename_over_placeholder(
    stage: &Dir,
    name: &Path,
    source: &File,
    target: &DestinationParent,
    leaf: &Path,
) -> Result<(), ArchiveError> {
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
    let placeholder = match target.parent.open_with(leaf, &options) {
        Ok(file) => file.into_std(),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            return Err(exists(target, leaf));
        }
        Err(error) => {
            return Err(ArchiveError::Io(format!(
                "could not create “{}” to publish the new file under: {error}",
                leaf.display()
            )));
        }
    };
    #[cfg(test)]
    crash::point(crash::Step::Placeholder)?;
    let names_placeholder = || {
        names(&target.parent, leaf, &placeholder)
            && placeholder.metadata().is_ok_and(|meta| meta.len() == 0)
    };
    let renamed = (|| {
        #[cfg(test)]
        if let Some(intrude) = INTRUDE_BEFORE_RENAME.with(std::cell::Cell::take) {
            intrude(&target.parent_path.join(leaf));
        }
        if !names_placeholder() {
            return Err(ArchiveError::DestinationChanged);
        }
        stage.rename(name, &target.parent, leaf).map_err(|error| {
            ArchiveError::Io(format!(
                "could not rename the new file over its placeholder “{}”: {error}",
                leaf.display()
            ))
        })
    })();
    if let Err(error) = renamed {
        if names_placeholder() {
            let _ = target.parent.remove_file(leaf);
        }
        return Err(error);
    }
    if !names(&target.parent, leaf, source) {
        return Err(ArchiveError::DestinationChanged);
    }
    Ok(())
}

/// Whether all names of the file `key`, which is open, have its identity. On
/// a volume that libfuse numbers, and on some others, each name has one of
/// its own.
fn names_share_identity(key: FileKey) -> bool {
    key.identities() != Identities::Unsure
}

/// Whether `leaf` in `folder` names the open file `held`. An open file
/// keeps its identity, so no other file can have it meanwhile.
pub(in crate::archive) fn names(folder: &Dir, leaf: &Path, held: &File) -> bool {
    #[cfg(all(test, unix))]
    if test_file_system::numbers_each_name(held) {
        return false;
    }
    open_regular_nofollow(folder, leaf)
        .map_err(ArchiveError::from)
        .and_then(|by_name| Ok(FileKey::of(&by_name)? == FileKey::of(held)?))
        .unwrap_or(false)
}

#[cfg(test)]
type PlaceHook = Box<dyn FnMut(&Path)>;

#[cfg(test)]
thread_local! {
    /// Run with the path of each file that this thread is about to publish.
    pub(in crate::archive) static BEFORE_PLACE: std::cell::RefCell<Option<PlaceHook>> =
        const { std::cell::RefCell::new(None) };
    /// Run once on the next placeholder, before its name is checked and
    /// renamed over, with the placeholder's path: a test puts another file
    /// there.
    pub(in crate::archive) static INTRUDE_BEFORE_RENAME: std::cell::Cell<Option<fn(&Path)>> =
        const { std::cell::Cell::new(None) };
    /// Run once after the next hard link publishes a file, with its
    /// published path: a test puts another file under the name.
    pub(in crate::archive) static INTRUDE_AFTER_LINK: std::cell::Cell<Option<fn(&Path)>> =
        const { std::cell::Cell::new(None) };
}

fn exists(target: &DestinationParent, leaf: &Path) -> ArchiveError {
    ArchiveError::DestinationExists(target.parent_path.join(leaf).to_string_lossy().into_owned())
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

/// The file system has no hard links: `ENOTSUP` on macOS's FAT and exFAT,
/// `EPERM` from Linux's vfat and exfat, and on Windows FAT the errors for a
/// function the volume does not have.
fn links_unsupported(error: &io::Error) -> bool {
    let code = error.raw_os_error();
    error.kind() == io::ErrorKind::Unsupported
        || folder::not_granted(error)
        // EPERM
        || (cfg!(target_os = "linux") && code == Some(1))
        // ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED, ERROR_CALL_NOT_IMPLEMENTED
        || (cfg!(windows) && matches!(code, Some(1 | 50 | 120)))
}

/// The file system cannot rename without replacing: `ENOTSUP` on macOS's
/// FAT and exFAT, `EINVAL` on a Linux file system without
/// `RENAME_NOREPLACE`, and `Unsupported` on FreeBSD 14.
fn exclusive_rename_unsupported(error: &io::Error) -> bool {
    let code = error.raw_os_error();
    error.kind() == io::ErrorKind::Unsupported
        // EINVAL
        || (cfg!(target_os = "linux") && code == Some(22))
        || (cfg!(windows) && matches!(code, Some(1 | 50 | 120)))
}

/// Tests make the destination's file system lack hard links, or hard links
/// and an exclusive rename, or one number for all names of a file, on one
/// thread with [`test_file_system::lack`], or for a whole run with
/// `ARCFORGE_TEST_PUBLICATION=rename` or `copy`.
#[cfg(test)]
pub(in crate::archive) mod test_file_system {
    use std::cell::Cell;

    use crate::archive::stamp::Forgetting;
    #[cfg(unix)]
    use crate::archive::stamp::Identities;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(in crate::archive) enum Lacks {
        Nothing,
        HardLinks,
        HardLinksAndExclusiveRename,
        /// Nothing says that two names are of one file: the volume has hard
        /// links and gives each name an inode number of its own, as sshfs
        /// does. It has no exclusive rename either.
        #[cfg(unix)]
        OneNumberForAFile,
    }

    thread_local! {
        static LACKS: Cell<Option<Lacks>> = const { Cell::new(None) };
    }

    /// What this thread's publications lack until the guard is dropped.
    pub(in crate::archive) fn lack(lacks: Lacks) -> Guard {
        LACKS.with(|slot| slot.set(Some(lacks)));
        #[cfg(unix)]
        if lacks == Lacks::OneNumberForAFile {
            return Guard(Some(Forgetting::on(Identities::Unsure)));
        }
        Guard(None)
    }

    pub(in crate::archive) struct Guard(#[expect(dead_code)] Option<Forgetting>);

    impl Drop for Guard {
        fn drop(&mut self) {
            LACKS.with(|slot| slot.set(None));
        }
    }

    /// Whether the system itself has an exclusive rename. FreeBSD has it
    /// since 15.1, and a test there finds it missing on 14.
    pub(in crate::archive) fn system_renames_exclusively(folder: &std::path::Path) -> bool {
        #[cfg(target_os = "freebsd")]
        {
            let open = std::fs::File::open(folder).unwrap();
            arcforge_platform_fs::rename_exclusive(&open, "no such file", &open, "free")
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        }
        #[cfg(not(target_os = "freebsd"))]
        {
            let _ = folder;
            true
        }
    }

    /// Whether an extraction on this thread makes no hard link either.
    pub(in crate::archive) fn refuses_hard_links() -> bool {
        matches!(
            LACKS.with(Cell::get),
            Some(Lacks::HardLinks | Lacks::HardLinksAndExclusiveRename)
        )
    }

    /// Whether the open `file` has several names, each of which has an inode
    /// number of its own.
    #[cfg(unix)]
    pub(super) fn numbers_each_name(file: &std::fs::File) -> bool {
        use std::os::unix::fs::MetadataExt as _;
        lacks() == Lacks::OneNumberForAFile
            && file.metadata().is_ok_and(|metadata| metadata.nlink() > 1)
    }

    /// Whether an extraction on this thread has no exclusive rename either.
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
    pub(in crate::archive) fn refuses_exclusive_rename() -> bool {
        LACKS
            .with(Cell::get)
            .is_some_and(|lacks| lacks != Lacks::Nothing && lacks != Lacks::HardLinks)
    }

    /// Whether a new file on this thread cannot be linked to its name.
    pub(super) fn refuses_links() -> bool {
        matches!(
            lacks(),
            Lacks::HardLinks | Lacks::HardLinksAndExclusiveRename
        )
    }

    /// Whether a new file on this thread cannot be renamed exclusively.
    pub(super) fn refuses_renames() -> bool {
        !matches!(lacks(), Lacks::Nothing | Lacks::HardLinks)
    }

    fn lacks() -> Lacks {
        LACKS.with(Cell::get).unwrap_or_else(|| {
            match std::env::var("ARCFORGE_TEST_PUBLICATION").as_deref() {
                Ok("rename") => Lacks::HardLinks,
                Ok("copy") => Lacks::HardLinksAndExclusiveRename,
                _ => Lacks::Nothing,
            }
        })
    }
}
