use std::ops::ControlFlow;

use crate::error::{Error, Result};

/// What is being done.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Phase {
    /// The list is read.
    Reading,
    /// The changes are put in the list.
    Planning,
    /// The new archive is written.
    Writing,
    /// The new archive is read back.
    Checking,
}

/// How far the work is. A callback gets one often, and stops the work with
/// [`ControlFlow::Break`]. The work then ends with [`Error::Canceled`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct Progress {
    pub phase: Phase,
    /// How many entries were read, or how many files were written.
    pub done: u64,
    /// How many there are, or 0 when that is not known yet.
    pub total: u64,
    /// The bytes that were written or read back.
    pub bytes: u64,
}

pub(crate) type Watch<'a> = dyn FnMut(Progress) -> ControlFlow<()> + 'a;

/// The callback of a method that has none.
pub(crate) fn unwatched(_: Progress) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// Counts for the callback.
pub(crate) struct Count<'a, 'b> {
    watch: &'a mut Watch<'b>,
    at: Progress,
}

impl<'a, 'b> Count<'a, 'b> {
    pub fn new(watch: &'a mut Watch<'b>, phase: Phase, total: u64) -> Self {
        Self {
            watch,
            at: Progress {
                phase,
                done: 0,
                total,
                bytes: 0,
            },
        }
    }

    pub fn done(&mut self, done: u64) {
        self.at.done = done;
    }

    pub fn one_more(&mut self) {
        self.at.done += 1;
    }

    pub fn bytes(&mut self, count: usize) {
        self.at.bytes += count as u64;
    }

    /// Tell the callback, and fail when it wants to stop.
    pub fn report(&mut self) -> Result<()> {
        match (self.watch)(self.at) {
            ControlFlow::Continue(()) => Ok(()),
            ControlFlow::Break(()) => Err(Error::Canceled),
        }
    }
}
