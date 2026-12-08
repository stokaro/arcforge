//! Bytes a native preview host lends ArcForge (#94).
//!
//! Explorer hands a preview handler an `IStream`, not a path. A
//! [`HostStream`] reads such a stream in place as a [`ReadSource`]: the
//! host owns it, ArcForge borrows it for one preview request and drops it
//! when the request ends. A provider that reads sources in place (ZIP)
//! reads it there; for one that reads only files, the open copies it into a
//! private file within the request's copy limit, under a budget of its own,
//! or refuses it.
//!
//! The host's reads are not interruptible: a stream that blocks inside one
//! call holds the worker that made it, never the host's UI thread. Each
//! call asks for at most [`READ_CHUNK`] bytes, so the traversal's deadline
//! and cancellation are checked between calls.

use std::fmt;
use std::io;
use std::sync::{Mutex, PoisonError};

use super::{READ_CHUNK, ReadSource, SourceIdentity, SourceLayer};
use crate::archive::ArchiveError;

/// What a host says about its bytes now. Comparing two stamps is how a
/// stream that changed under a request is found.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostStamp {
    /// The number of bytes, which a seekable stream must know.
    pub len: u64,
    /// The modification time in the host's own units, such as a Windows
    /// `FILETIME`, when it reports one. It is only compared, never shown.
    pub modified: Option<u64>,
}

/// A read-only, seekable byte stream a host lends: an `IStream`, a
/// borrowed handle. Implementations hold the host's object and translate
/// its calls; they never buffer the whole stream.
pub trait HostReader: Send {
    /// Read at most `buffer.len()` bytes at `offset` and return how many.
    /// Zero means the end; a shorter count is not an end.
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize>;

    /// The host's current length and modification time of the bytes. The
    /// first call also proves the stream can seek: an adapter measures the
    /// length by seeking, and a stream that cannot seek fails here with an
    /// error of kind [`io::ErrorKind::Unsupported`]. A host that keeps no
    /// modification time leaves it `None`, and only a change of length is
    /// then seen.
    fn stamp(&mut self) -> io::Result<HostStamp>;
}

/// A [`ReadSource`] over a stream a host lends for one request.
pub struct HostStream {
    reader: Mutex<Box<dyn HostReader>>,
    opened: HostStamp,
    identity: SourceIdentity,
}

impl fmt::Debug for HostStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostStream")
            .field("opened", &self.opened)
            .field("identity", &self.identity)
            .finish_non_exhaustive()
    }
}

impl HostStream {
    /// Borrow `reader`, which the host calls `name`, for one request. The
    /// name is shown and never opened. A stream that cannot say how long
    /// it is is refused: it cannot be read in place.
    pub fn new(mut reader: Box<dyn HostReader>, name: &str) -> Result<Self, ArchiveError> {
        let opened = reader.stamp().map_err(|error| {
            ArchiveError::Unsupported(format!(
                "the preview host's stream does not report its length: {error}"
            ))
        })?;
        Ok(Self {
            reader: Mutex::new(reader),
            identity: SourceIdentity {
                layers: vec![SourceLayer::Host {
                    name: name.to_owned(),
                    length: opened.len,
                }],
            },
            opened,
        })
    }

    /// The name the host gave the bytes.
    pub fn name(&self) -> &str {
        match self.identity.layers.first() {
            Some(SourceLayer::Host { name, .. }) => name,
            _ => "",
        }
    }
}

impl ReadSource for HostStream {
    fn len(&self) -> u64 {
        self.opened.len
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let Some(available) = self.opened.len.checked_sub(offset).filter(|left| *left > 0) else {
            return Ok(0);
        };
        let wanted = buffer
            .len()
            .min(READ_CHUNK)
            .min(usize::try_from(available).unwrap_or(usize::MAX));
        if wanted == 0 {
            return Ok(0);
        }
        let mut reader = self.reader.lock().unwrap_or_else(PoisonError::into_inner);
        let read = reader
            .read_at(offset, &mut buffer[..wanted])
            .map_err(|error| match error.kind() {
                io::ErrorKind::Unsupported => ArchiveError::Unsupported(format!(
                    "the preview host's stream cannot be read in place: {error}"
                )),
                _ => ArchiveError::from(error),
            })?;
        if read > wanted {
            // A fault of the host, not of the archive.
            return Err(ArchiveError::Io(
                "the preview host's stream returned more bytes than were asked for".into(),
            ));
        }
        if read == 0 {
            // The stream ended before the length it reported.
            return Err(ArchiveError::SourceChanged);
        }
        Ok(read)
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        let now = self
            .reader
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .stamp()
            .map_err(|_| ArchiveError::SourceChanged)?;
        if now == self.opened {
            Ok(())
        } else {
            Err(ArchiveError::SourceChanged)
        }
    }

    fn lent(&self) -> bool {
        true
    }
}
