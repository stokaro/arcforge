//! What an operation reads an archive from in order: one file, or the files
//! of a set where they are.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

use super::ReadSource;

/// A handle of its own, with its own position.
#[derive(Debug)]
pub(in crate::archive) enum SourceFile {
    One(File),
    Set {
        source: Arc<dyn ReadSource>,
        at: u64,
    },
}

impl From<File> for SourceFile {
    fn from(file: File) -> Self {
        Self::One(file)
    }
}

impl SourceFile {
    /// The files that `source` joins, from their start.
    pub(in crate::archive) fn set(source: &Arc<dyn ReadSource>) -> Self {
        Self::Set {
            source: Arc::clone(source),
            at: 0,
        }
    }

    /// Another handle. That of one file shares its position.
    pub(in crate::archive) fn try_clone(&self) -> io::Result<Self> {
        Ok(match self {
            Self::One(file) => Self::One(file.try_clone()?),
            Self::Set { source, at } => Self::Set {
                source: Arc::clone(source),
                at: *at,
            },
        })
    }

    /// Read at `offset`. The position of one file moves on Windows.
    pub(in crate::archive) fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
        match self {
            Self::One(file) => read_at(file, buffer, offset),
            Self::Set { source, .. } => source.read_at(offset, buffer).map_err(io::Error::other),
        }
    }
}

impl Read for SourceFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::One(file) => file.read(buffer),
            Self::Set { source, at } => {
                let count = source.read_at(*at, buffer).map_err(io::Error::other)?;
                *at += count as u64;
                Ok(count)
            }
        }
    }
}

impl Seek for SourceFile {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        match self {
            Self::One(file) => file.seek(position),
            Self::Set { source, at } => {
                let to = match position {
                    SeekFrom::Start(to) => Some(to),
                    SeekFrom::End(by) => source.len().checked_add_signed(by),
                    SeekFrom::Current(by) => at.checked_add_signed(by),
                };
                *at = to.ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "a seek before the first file")
                })?;
                Ok(*at)
            }
        }
    }
}

/// Read at `offset` without moving a position another reader relies on.
#[cfg(unix)]
pub(in crate::archive) fn read_at(
    file: &File,
    buffer: &mut [u8],
    offset: u64,
) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buffer, offset)
}

/// Read at `offset`. Windows moves the handle's position too, which no
/// reader of this handle relies on.
#[cfg(windows)]
pub(in crate::archive) fn read_at(
    file: &File,
    buffer: &mut [u8],
    offset: u64,
) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buffer, offset)
}

#[cfg(not(any(unix, windows)))]
pub(in crate::archive) fn read_at(
    mut file: &File,
    buffer: &mut [u8],
    offset: u64,
) -> io::Result<usize> {
    file.seek(SeekFrom::Start(offset))?;
    file.read(buffer)
}
