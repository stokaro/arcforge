//! The way out for a file that a mounted archive decodes without a copy.

use std::io::{self, Write};

use crate::archive::EntryId;

/// Passes on the bytes of one entry. If a damaged neighbor ends the first
/// attempt, the second one decodes the same entry from its start again and
/// skips what is already out.
pub(super) struct Outlet<'a> {
    pub entry: EntryId,
    sink: &'a mut dyn Write,
    sent: u64,
    skip: u64,
    /// The receiver refused bytes. Another decode would not help.
    pub closed: bool,
}

impl<'a> Outlet<'a> {
    pub fn new(entry: EntryId, sink: &'a mut dyn Write) -> Self {
        Self {
            entry,
            sink,
            sent: 0,
            skip: 0,
            closed: false,
        }
    }

    pub fn restart(&mut self) {
        self.skip = self.sent;
    }
}

impl Write for Outlet<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let known = bytes
            .len()
            .min(usize::try_from(self.skip).unwrap_or(usize::MAX));
        self.skip -= known as u64;
        let new = &bytes[known..];
        self.sink
            .write_all(new)
            .inspect_err(|_| self.closed = true)?;
        self.sent += new.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.sink.flush()
    }
}
