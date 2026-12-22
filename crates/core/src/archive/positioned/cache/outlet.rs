//! The way out for a file that a mounted archive decodes without a copy.

use std::io::{self, Write};

use crate::archive::EntryId;

/// Passes on the bytes of one entry. If a damaged neighbor ends the first
/// attempt, the second one decodes the same entry from its start again and
/// skips what is already out. That part must be the same again, because the
/// first attempt passed no check.
pub(super) struct Outlet<'a> {
    pub entry: EntryId,
    sink: &'a mut dyn Write,
    sent: u64,
    sum: crc32fast::Hasher,
    /// What to skip still, and the checksum of what was skipped.
    skip: u64,
    skipped: crc32fast::Hasher,
    /// The receiver refused bytes. Another decode would not help.
    pub closed: bool,
}

impl<'a> Outlet<'a> {
    pub fn new(entry: EntryId, sink: &'a mut dyn Write) -> Self {
        Self {
            entry,
            sink,
            sent: 0,
            sum: crc32fast::Hasher::new(),
            skip: 0,
            skipped: crc32fast::Hasher::new(),
            closed: false,
        }
    }

    pub fn restart(&mut self) {
        self.skip = self.sent;
        self.skipped.reset();
    }
}

impl Write for Outlet<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let known = bytes
            .len()
            .min(usize::try_from(self.skip).unwrap_or(usize::MAX));
        if known > 0 {
            self.skipped.update(&bytes[..known]);
            self.skip -= known as u64;
            if self.skip == 0 && self.skipped.clone().finalize() != self.sum.clone().finalize() {
                return Err(io::Error::other("The file reads differently each time."));
            }
        }
        let new = &bytes[known..];
        self.sink
            .write_all(new)
            .inspect_err(|_| self.closed = true)?;
        self.sum.update(new);
        self.sent += new.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.sink.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_attempt_continues_the_first_one_only_with_the_same_bytes() {
        let mut out = Vec::new();
        let mut outlet = Outlet::new(0, &mut out);
        outlet.write_all(b"first half, ").unwrap();
        outlet.restart();
        outlet.write_all(b"first ").unwrap();
        outlet.restart();
        outlet.write_all(b"first half, second").unwrap();
        outlet.restart();
        outlet.write_all(b"first half, ").unwrap();
        assert!(outlet.write_all(b"SECOND").is_err());
        assert_eq!(out, b"first half, second");
    }
}
