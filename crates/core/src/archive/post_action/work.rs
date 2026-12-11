//! Progress and cancellation of the actions, which can read and copy as
//! much as the archive operation itself.

use std::path::{Path, PathBuf};

use super::files::Kept;
use super::plan::PostActionStep;
use crate::archive::CancellationToken;

/// What an action is doing, for a progress display.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PostActionProgress {
    pub step: PostActionStep,
    pub work: PostActionWork,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PostActionWork {
    /// Reading every entry of the new archive back.
    ReadingArchive { entries: usize, total: usize },
    /// Reading a source again, to compare it with the archive or its copy.
    Comparing {
        path: PathBuf,
        bytes: u64,
        total: u64,
    },
    /// Copying a source to another volume. Where the system copies a file
    /// in one call, the bytes advance a file at a time.
    Copying {
        path: PathBuf,
        bytes: u64,
        total: u64,
    },
    /// Moving a source to the Trash or the folder.
    Moving { path: PathBuf },
    /// A program runs, for this many seconds so far.
    Running { program: PathBuf, seconds: u64 },
}

/// One action's progress and cancellation.
pub(super) struct Work<'a> {
    cancel: &'a CancellationToken,
    progress: &'a mut dyn FnMut(PostActionWork),
}

impl<'a> Work<'a> {
    pub fn new(cancel: &'a CancellationToken, progress: &'a mut dyn FnMut(PostActionWork)) -> Self {
        Self { cancel, progress }
    }

    pub fn cancel(&self) -> &'a CancellationToken {
        self.cancel
    }

    pub fn check(&self) -> Result<(), Kept> {
        if self.cancel.is_cancelled() {
            Err(Kept::cancelled())
        } else {
            Ok(())
        }
    }

    pub fn report(&mut self, work: PostActionWork) {
        (self.progress)(work);
    }

    pub fn comparing(&mut self, path: &Path, bytes: u64, total: u64) {
        self.report(PostActionWork::Comparing {
            path: path.to_owned(),
            bytes,
            total,
        });
    }

    /// The rest of an action that must not stop halfway, such as removing a
    /// source whose copy is complete.
    pub fn uninterrupted<T>(&mut self, act: impl FnOnce(&mut Work<'_>) -> T) -> T {
        let cancel = CancellationToken::new();
        act(&mut Work {
            cancel: &cancel,
            progress: &mut *self.progress,
        })
    }
}
