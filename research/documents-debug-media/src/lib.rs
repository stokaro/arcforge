//! Extraction prototypes for PDF, PDB/MSF, SWF and FLV. Evidence, not a product.
//!
//! Every reader returns rows that keep the source object apart from what was
//! made of it. Scripts are bytes. No URL in any input is opened.

pub mod flv;
pub mod pdb;
pub mod pdf;
pub mod portable_pdb;
pub mod swf_view;

use anyhow::{Result, bail};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

/// What an output is, so that a decoded file is never taken for a stored one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Bytes as the container stores them.
    Raw,
    /// The stored object with its container's compression undone.
    Unpacked,
    /// A new file that this code built from the object.
    Generated,
    /// A fact that has no bytes to save, such as an address or a source path.
    Note,
}

#[derive(Debug, Clone)]
pub struct Row {
    pub kind: Kind,
    /// The object, stream or tag the bytes came from.
    pub source: String,
    pub name: String,
    pub data: Vec<u8>,
    pub note: String,
}

impl Row {
    pub fn new(
        kind: Kind,
        source: impl Into<String>,
        name: impl Into<String>,
        data: Vec<u8>,
    ) -> Self {
        Self {
            kind,
            source: source.into(),
            name: name.into(),
            data,
            note: String::new(),
        }
    }
    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }
}

pub fn sha256(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

pub fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

/// Output bytes, steps and a stop flag shared by everything one read does.
pub struct Budget<'a> {
    pub bytes: u64,
    pub steps: u64,
    pub cancel: &'a AtomicBool,
}

impl<'a> Budget<'a> {
    pub fn new(bytes: u64, steps: u64, cancel: &'a AtomicBool) -> Self {
        Self {
            bytes,
            steps,
            cancel,
        }
    }
    pub fn step(&mut self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            bail!("canceled");
        }
        let Some(left) = self.steps.checked_sub(1) else {
            bail!("too many objects")
        };
        self.steps = left;
        Ok(())
    }
    pub fn take(&mut self, bytes: u64) -> Result<()> {
        self.step()?;
        let Some(left) = self.bytes.checked_sub(bytes) else {
            bail!("output limit reached")
        };
        self.bytes = left;
        Ok(())
    }
    /// Copy a slice of the input, charged to the budget.
    pub fn copy(&mut self, data: &[u8]) -> Result<Vec<u8>> {
        self.take(data.len() as u64)?;
        Ok(data.to_vec())
    }
    /// Read a decoder to its end in 64 KiB steps. The buffer grows with the
    /// data, never with a declared size.
    pub fn read(&mut self, mut from: impl Read) -> Result<Vec<u8>> {
        let (mut out, mut block) = (Vec::new(), vec![0; 64 << 10]);
        loop {
            let got = from.read(&mut block)?;
            if got == 0 {
                return Ok(out);
            }
            self.take(got as u64)?;
            out.extend_from_slice(&block[..got]);
        }
    }
}

/// Little- and big-endian fields of a byte slice, with every range checked.
pub trait Fields {
    fn span(&self, at: usize, len: usize) -> Result<&[u8]>;
    fn le16(&self, at: usize) -> Result<u16> {
        Ok(u16::from_le_bytes(self.span(at, 2)?.try_into()?))
    }
    fn le32(&self, at: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(self.span(at, 4)?.try_into()?))
    }
    fn le64(&self, at: usize) -> Result<u64> {
        Ok(u64::from_le_bytes(self.span(at, 8)?.try_into()?))
    }
    fn be24(&self, at: usize) -> Result<usize> {
        let b = self.span(at, 3)?;
        Ok(usize::from(b[0]) << 16 | usize::from(b[1]) << 8 | usize::from(b[2]))
    }
    /// The text up to the next NUL.
    fn text(&self, at: usize) -> Result<String>;
}

impl Fields for [u8] {
    fn span(&self, at: usize, len: usize) -> Result<&[u8]> {
        at.checked_add(len)
            .and_then(|end| self.get(at..end))
            .ok_or_else(|| anyhow::anyhow!("range {at}+{len} is outside {} bytes", self.len()))
    }
    fn text(&self, at: usize) -> Result<String> {
        let rest = self.span(at, self.len().saturating_sub(at))?;
        let Some(end) = rest.iter().position(|b| *b == 0) else {
            bail!("text without an end")
        };
        Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
    }
}
