//! Checked original-byte windows with no whole-entry checksum result.

use std::fmt;

use super::{ArchiveError, ArchiveLimits, CancellationToken, EntryId, Origin, check_origin};

/// A read allocates and returns at most this many entry bytes.
pub const PREVIEW_WINDOW_BYTES: usize = 4096;

/// Original bytes at an entry-relative offset. Even a single window that
/// covers the whole entry has no checksum result.
#[derive(Debug)]
pub struct EntryPreviewWindow {
    pub offset: u64,
    pub bytes: Vec<u8>,
}

/// A directly seekable view bound to the opened archive source. Call a
/// window read on a worker: it checks source identity and performs I/O.
#[derive(Debug)]
pub struct EntryPreviewRange {
    entry: EntryId,
    size: u64,
    reader: Box<dyn RangeReader>,
    origin: Option<Origin>,
}

pub(super) trait RangeReader: fmt::Debug + Send + Sync {
    fn read_at(
        &self,
        offset: u64,
        bytes: &mut [u8],
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError>;
}

impl EntryPreviewRange {
    pub(super) fn new(entry: EntryId, size: u64, reader: impl RangeReader + 'static) -> Self {
        Self {
            entry,
            size,
            reader: Box::new(reader),
            origin: None,
        }
    }

    pub fn entry_id(&self) -> EntryId {
        self.entry
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// Read one window, or an empty window at or beyond this entry's end.
    /// Each request has its own read and time budget, and its own token.
    pub fn read(
        &self,
        offset: u64,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<EntryPreviewWindow, ArchiveError> {
        cancel.check()?;
        check_origin(self.origin.as_ref())?;
        let size = self
            .size
            .saturating_sub(offset)
            .min(PREVIEW_WINDOW_BYTES as u64) as usize;
        let mut bytes = vec![0; size];
        self.reader.read_at(offset, &mut bytes, limits, cancel)?;
        check_origin(self.origin.as_ref())?;
        cancel.check()?;
        Ok(EntryPreviewWindow { offset, bytes })
    }

    pub(super) fn with_origin(mut self, origin: Option<Origin>) -> Self {
        self.origin = origin;
        self
    }
}
