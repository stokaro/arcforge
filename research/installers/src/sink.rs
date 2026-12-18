//! Where members go, with the two things every reader must honor: a limit on
//! the bytes written and a way to stop.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

use crate::{Error, Result, damaged};

/// What a reader produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub size: u64,
    pub sha256: String,
    /// What the file itself let the reader check, for example `crc32`.
    pub check: &'static str,
}

pub struct Sink {
    pub members: Vec<Member>,
    /// Things a reader saw and did not extract.
    pub notes: Vec<String>,
    taken: HashSet<String>,
    out: Option<PathBuf>,
    left: u64,
    cancel: Arc<AtomicBool>,
}

const CHUNK: usize = 64 * 1024;

impl Sink {
    pub fn new(out: Option<PathBuf>, limit: u64, cancel: Arc<AtomicBool>) -> Self {
        Sink {
            members: Vec::new(),
            notes: Vec::new(),
            taken: HashSet::new(),
            out,
            left: limit,
            cancel,
        }
    }

    pub fn check_canceled(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Error::Canceled);
        }
        Ok(())
    }

    /// Read a decoder to its end. The output may not pass the limit, and must
    /// be `expected` bytes when the file declares a size.
    pub fn decode(&mut self, mut from: impl Read, expected: Option<u64>) -> Result<Vec<u8>> {
        if expected.is_some_and(|size| size > self.left) {
            return Err(Error::Limit);
        }
        let cap = expected.unwrap_or(self.left);
        let mut out = Vec::new();
        let mut chunk = [0; CHUNK];
        loop {
            self.check_canceled()?;
            let n = match from.read(&mut chunk) {
                Ok(n) => n,
                Err(error) => return damaged(format!("compressed data: {error}")),
            };
            if n == 0 {
                break;
            }
            if out.len() as u64 + n as u64 > cap {
                return match expected {
                    Some(size) => damaged(format!("more than the declared {size} bytes")),
                    None => Err(Error::Limit),
                };
            }
            out.extend_from_slice(&chunk[..n]);
        }
        if let Some(size) = expected.filter(|&size| size != out.len() as u64) {
            return damaged(format!("{} bytes, {size} declared", out.len()));
        }
        Ok(out)
    }

    /// Accept a finished member.
    pub fn put(&mut self, name: &str, data: &[u8], check: &'static str) -> Result<()> {
        self.check_canceled()?;
        self.left = self
            .left
            .checked_sub(data.len() as u64)
            .ok_or(Error::Limit)?;
        let name = self.unused(safe_name(name)?);
        if let Some(root) = &self.out {
            write_new(root, &name, data).map_err(|e| Error::Damaged(format!("{name}: {e}")))?;
        }
        self.members.push(Member {
            name,
            size: data.len() as u64,
            sha256: hex(&Sha256::digest(data)),
            check,
        });
        Ok(())
    }

    /// An installer may hold two files for one path and pick one at run time.
    fn unused(&mut self, name: String) -> String {
        let mut candidate = name.clone();
        let mut number = 2;
        while !self.taken.insert(candidate.to_lowercase()) {
            candidate = format!("{name} ({number})");
            number += 1;
        }
        candidate
    }

    pub fn note(&mut self, note: impl Into<String>) {
        self.notes.push(note.into());
    }
}

/// A relative path with `/`. Both separators split, because every format here
/// is of Windows origin. A name that could leave the destination is refused.
fn safe_name(name: &str) -> Result<String> {
    let parts: Vec<&str> = name
        .split(['\\', '/'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let bad =
        |part: &&str| *part == ".." || part.contains(':') || part.chars().any(char::is_control);
    if parts.is_empty() || parts.iter().any(bad) {
        return damaged(format!("unsafe name {name:?}"));
    }
    Ok(parts.join("/"))
}

fn write_new(root: &Path, name: &str, data: &[u8]) -> std::io::Result<()> {
    let path = root.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::File::create_new(path)?;
    std::io::Write::write_all(&mut file, data)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
