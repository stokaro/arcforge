//! A part of a source that is read forward, for a decoder that stays open from
//! one file to the next and so cannot borrow the reader of a pass.

use std::io::{self, Read};
use std::sync::Arc;

use crate::archive::source::ReadSource;

pub(in crate::archive) struct Forward {
    source: Arc<dyn ReadSource>,
    at: u64,
    end: u64,
    /// The bytes that [`Forward::taken`] has not given yet.
    read: u64,
}

impl Forward {
    pub fn new(source: Arc<dyn ReadSource>, at: u64, end: u64) -> Self {
        Self {
            source,
            at,
            end,
            read: 0,
        }
    }

    /// The bytes of the source read since the last call, for the reader that
    /// counts them.
    pub fn taken(&mut self) -> u64 {
        std::mem::take(&mut self.read)
    }
}

impl Read for Forward {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = usize::try_from(self.end - self.at).unwrap_or(usize::MAX);
        let count = buffer.len().min(left);
        let count = self
            .source
            .read_at(self.at, &mut buffer[..count])
            .map_err(io::Error::other)?;
        self.at += count as u64;
        self.read += count as u64;
        Ok(count)
    }
}
