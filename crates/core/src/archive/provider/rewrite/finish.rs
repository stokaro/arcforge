//! The end of a save: what reads the published file holds it by its new
//! name, every handle opened through the private folder is closed, and the
//! folder goes.
//!
//! A file that is removed while it is open is no problem on a local disk.
//! On NFS and FUSE the client keeps such a file in its folder under a name
//! of its own, `.nfs…` or `.fuse_hidden…`, until the last handle to it is
//! closed, so the private folder is not empty and stays (#1063). Linux does
//! this for a handle that was opened through the removed name. macOS does it
//! for any handle to the file, also one opened through the published name:
//! there the document has to let go of the file for the moment in which the
//! staged name is removed.

use std::fs::File;
use std::path::Path;
use std::time::SystemTime;

use same_file::Handle;

use super::super::super::destination::DestinationParent;
use super::super::super::source::FileKey;
use super::super::super::stamp::FileMark;
use super::super::super::tar::nameless_file;
use super::super::super::{ArchiveError, folder};
use super::{StagingZip, open_regular_nofollow};

/// Give a published file to what reads it from now on, which closes the
/// handle it had. While the private folder is removed that can be an empty
/// file without a name.
pub(in crate::archive) type Hold<'h> = &'h mut dyn FnMut(File) -> Result<(), ArchiveError>;

/// The published file, by what tells it from another one while no handle
/// keeps its number from being used again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Written {
    key: FileKey,
    length: u64,
    modified: Option<SystemTime>,
}

impl Written {
    fn of(file: &File) -> Result<Self, ArchiveError> {
        let metadata = file.metadata()?;
        Ok(Self {
            key: FileKey::of(file)?,
            length: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

/// The file that has the name `leaf`.
fn named(target: &DestinationParent, leaf: &Path) -> Result<(File, Written), ArchiveError> {
    let file = open_regular_nofollow(&target.parent, leaf)?;
    let written = Written::of(&file)?;
    Ok((file, written))
}

impl StagingZip<'_> {
    /// End the save of the file `staged`, which has the destination's name.
    /// Returns a warning for each thing that was not done.
    pub(in crate::archive) fn finish(self, staged: Handle, hold: Hold<'_>) -> Vec<String> {
        let leaf = &self.cleanup.target.leaf;
        self.finish_named(Path::new(leaf), staged, hold)
    }

    /// [`Self::finish`] for the first of several files, published as `leaf`.
    pub(in crate::archive) fn finish_named(
        self,
        leaf: &Path,
        staged: Handle,
        hold: Hold<'_>,
    ) -> Vec<String> {
        let target = self.cleanup.target;
        let mut warnings = Vec::new();
        // Open the published name while `staged` still holds the file, so
        // that no other file can have its number.
        let published = FileKey::of(staged.as_file()).and_then(|key| {
            let (file, written) = named(target, leaf)?;
            if written.key != key {
                return Err(ArchiveError::DestinationChanged);
            }
            let mark = FileMark::of(&file)?;
            hold(file)?;
            Ok((written, mark))
        });
        drop(staged);
        if let Some(kept) = self.retained_output_warning() {
            warnings.push(kept);
        } else {
            self.remove_names();
            let held = published.and_then(|written| {
                if folder::is_empty(&self.directory) {
                    Ok(())
                } else {
                    self.let_go(leaf, written, hold)
                }
            });
            warnings.extend(held.err().map(|error| {
                format!("the new archive is published, but could not be reopened: {error}")
            }));
        }
        warnings.extend(self.publication_flush_warning());
        warnings
    }

    /// Remove the names that the published files have in the private folder.
    pub(super) fn remove_names(&self) {
        if let Some(journal) = self.journal_slot().as_mut() {
            let _ = journal.discarding();
        }
        for name in self.staged_names() {
            let _ = folder::remove_staged(&self.directory, &name);
            self.unlinked(&name);
        }
    }

    /// Close the published file until the client of its network volume has
    /// removed it from the private folder, and open it again.
    fn let_go(
        &self,
        leaf: &Path,
        (written, mark): (Written, FileMark),
        hold: Hold<'_>,
    ) -> Result<(), ArchiveError> {
        let (_folder, nothing) = nameless_file("published")?;
        hold(nothing)?;
        folder::wait_until_empty(&self.directory);
        #[cfg(all(test, target_os = "linux"))]
        if let Some(intrude) = WHILE_CLOSED.with(std::cell::Cell::take) {
            intrude(&self.cleanup.target.parent_path.join(leaf));
        }
        let (file, now) = named(self.cleanup.target, leaf)?;
        if now != written && !mark.is_like(&file) {
            return Err(ArchiveError::DestinationChanged);
        }
        hold(file)
    }
}

#[cfg(all(test, target_os = "linux"))]
thread_local! {
    /// Run once with the published path while nothing holds the file.
    pub(in crate::archive) static WHILE_CLOSED: std::cell::Cell<Option<fn(&Path)>> =
        const { std::cell::Cell::new(None) };
}
