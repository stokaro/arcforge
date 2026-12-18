//! Where every prototype writes: a digest with an output limit and a
//! cancellation flag, both checked before each write.

use std::{
    io::{self, Write},
    sync::atomic::{AtomicBool, Ordering},
};

use sha2::{Digest, Sha256};

pub struct Control {
    /// The most bytes one fork or file may produce.
    pub limit: u64,
    pub cancelled: AtomicBool,
}

impl Control {
    pub fn new(limit: u64) -> Self {
        Self {
            limit,
            cancelled: AtomicBool::new(false),
        }
    }

    /// Fail when the caller cancelled or `bytes` is over the limit.
    pub fn check(&self, bytes: u64) -> io::Result<()> {
        if self.cancelled.load(Ordering::Relaxed) {
            // Not `Interrupted`: `io::copy` would try again.
            return Err(io::Error::other("cancelled"));
        }
        if bytes > self.limit {
            return Err(io::Error::other("output limit"));
        }
        Ok(())
    }
}

pub struct Sink<'a> {
    control: &'a Control,
    digest: Sha256,
    pub written: u64,
}

impl<'a> Sink<'a> {
    pub fn new(control: &'a Control) -> Self {
        Self {
            control,
            digest: Sha256::new(),
            written: 0,
        }
    }

    pub fn finish(self) -> (u64, String) {
        let hex = self
            .digest
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        (self.written, hex)
    }
}

impl Write for Sink<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.control.check(self.written + bytes.len() as u64)?;
        self.digest.update(bytes);
        self.written += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
