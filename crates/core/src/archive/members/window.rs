//! The last bytes of a file, which the matches of an LZ77 decoder refer to,
//! and what of them still goes to the output.

use std::io;

use crate::archive::ArchiveError;

/// The farthest a match reaches back, and what a decoder keeps.
pub(in crate::archive) const WINDOW: usize = 64 * 1024;

pub(in crate::archive) type Sink<'a> = &'a mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>;

pub(in crate::archive) struct Window<'a> {
    ring: Vec<u8>,
    at: usize,
    sent: usize,
    produced: u64,
    size: u64,
    sink: Sink<'a>,
}

impl<'a> Window<'a> {
    /// `size` is what the file decodes to.
    pub fn new(size: u64, sink: Sink<'a>) -> Self {
        Self {
            ring: vec![0; WINDOW],
            at: 0,
            sent: 0,
            produced: 0,
            size,
            sink,
        }
    }

    pub fn done(&self) -> bool {
        self.produced >= self.size
    }

    /// How many bytes are still to come.
    #[inline]
    pub fn left(&self) -> u64 {
        self.size.saturating_sub(self.produced)
    }

    pub fn send(&mut self) -> io::Result<()> {
        if self.sent < self.at {
            (self.sink)(&self.ring[self.sent..self.at]).map_err(io::Error::other)?;
        }
        self.sent = self.at;
        Ok(())
    }

    /// Go on `count` bytes, which are in the ring and do not pass its end.
    #[inline]
    fn advance(&mut self, count: usize) -> io::Result<()> {
        self.at += count;
        self.produced += count as u64;
        if self.at == WINDOW {
            self.send()?;
            self.at = 0;
            self.sent = 0;
        }
        Ok(())
    }

    /// Add one byte. There must be one [left](Self::left).
    #[inline]
    pub fn literal(&mut self, byte: u8) -> io::Result<()> {
        self.ring[self.at] = byte;
        self.advance(1)
    }

    /// Repeat `length` bytes from `distance` back, which is 1 to [`WINDOW`].
    /// What passes the size of the file is left out. `false` when the file
    /// has no bytes that far back.
    #[inline]
    pub fn repeat(&mut self, distance: usize, length: usize) -> io::Result<bool> {
        if distance as u64 > self.produced {
            return Ok(false);
        }
        let mut left = self.left().min(length as u64) as usize;
        while left > 0 {
            let from = (self.at + WINDOW - distance) % WINDOW;
            // A piece that wraps nowhere and does not read what it writes.
            let count = left.min(distance).min(WINDOW - from).min(WINDOW - self.at);
            self.ring.copy_within(from..from + count, self.at);
            self.advance(count)?;
            left -= count;
        }
        Ok(true)
    }
}
