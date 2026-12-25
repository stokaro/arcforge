//! Checked original-byte windows and UTF-8 previews.

use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

use super::source::{ReadSource, SourceIdentity};
use super::{ArchiveError, ArchiveLimits, CancellationToken, EntryId, Origin, check_origin};

/// The number of original entry bytes in a page.
pub const PREVIEW_WINDOW_BYTES: usize = 4096;

// A renderer supplies its own buffer. Check and read at most one block
// at a time even when it asks for more.
pub(super) const RANGE_READ_BYTES: usize = 128 * 1024;

/// A UTF-8 code point uses at most four bytes. A code point that starts
/// on another page can overlap this page by at most three bytes.
const UTF8_CONTEXT: usize = 3;

/// Original bytes at an entry-relative offset. The containing view
/// records whether the whole entry was verified.
#[derive(Debug)]
pub struct EntryPreviewWindow {
    pub offset: u64,
    pub bytes: Vec<u8>,
}

/// A byte window paired with UTF-8 text. Text belongs to the page
/// containing the first byte of each character. Joining consecutive
/// pages preserves the entry's decoded text.
#[derive(Debug)]
pub struct EntryPreviewPage {
    pub window: EntryPreviewWindow,
    pub text: String,
    /// Invalid byte sequences assigned to this page became U+FFFD.
    pub text_lossy: bool,
}

/// What the source proved before making the bytes available.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreviewRangeIntegrity {
    Partial,
    CompleteUnverified,
    Verified,
}

/// A directly seekable view bound to the opened archive source. Call a
/// window read on a worker: it checks source identity and performs I/O.
#[derive(Debug)]
pub struct EntryPreviewRange {
    entry: EntryId,
    size: u64,
    integrity: PreviewRangeIntegrity,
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

    fn prepared_spool(&self) -> Option<&std::sync::Arc<super::source::Spool>> {
        None
    }
}

impl EntryPreviewRange {
    pub(super) fn new(entry: EntryId, size: u64, reader: impl RangeReader + 'static) -> Self {
        Self {
            entry,
            size,
            integrity: PreviewRangeIntegrity::Partial,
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

    pub fn integrity(&self) -> PreviewRangeIntegrity {
        self.integrity
    }

    /// Read one window, or an empty window at or beyond this entry's end.
    /// Each request has its own read and time budget, and its own token.
    pub fn read(
        &self,
        offset: u64,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<EntryPreviewWindow, ArchiveError> {
        let size = self.window_size(offset);
        let bytes = self.read_bytes(offset, size, limits, cancel)?;
        Ok(EntryPreviewWindow { offset, bytes })
    }

    /// Read the same byte window with up to three context bytes on either
    /// side. The context is used only to complete UTF-8 characters.
    pub fn read_page(
        &self,
        offset: u64,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<EntryPreviewPage, ArchiveError> {
        let size = self.window_size(offset);
        if size == 0 {
            return Ok(EntryPreviewPage {
                window: self.read(offset, limits, cancel)?,
                text: String::new(),
                text_lossy: false,
            });
        }
        let start = offset.saturating_sub(UTF8_CONTEXT as u64);
        let before = (offset - start) as usize;
        let end = before + size;
        let read_size = (end as u64 + UTF8_CONTEXT as u64).min(self.size - start) as usize;
        let mut bytes = self.read_bytes(start, read_size, limits, cancel)?;
        let (text, text_lossy) = decode_page_text(&bytes, before..end);
        bytes.copy_within(before..end, 0);
        bytes.truncate(size);
        Ok(EntryPreviewPage {
            window: EntryPreviewWindow { offset, bytes },
            text,
            text_lossy,
        })
    }

    fn window_size(&self, offset: u64) -> usize {
        self.size
            .saturating_sub(offset)
            .min(PREVIEW_WINDOW_BYTES as u64) as usize
    }

    pub(super) fn read_bytes(
        &self,
        offset: u64,
        size: usize,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ArchiveError> {
        let mut bytes = vec![0; size];
        self.read_into(offset, &mut bytes, limits, cancel)?;
        Ok(bytes)
    }

    fn read_into(
        &self,
        offset: u64,
        bytes: &mut [u8],
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        cancel.check()?;
        check_origin(self.origin.as_ref())?;
        self.reader.read_at(offset, bytes, limits, cancel)?;
        check_origin(self.origin.as_ref())?;
        cancel.check()
    }

    /// Open a cursor for a user-requested renderer on a worker. Reads are
    /// canceled cooperatively and never carry more than 128 KiB per call.
    pub fn render_reader<'a>(&'a self, cancel: &'a CancellationToken) -> EntryPreviewReader<'a> {
        EntryPreviewReader {
            source: self,
            limits: ArchiveLimits::user_started(),
            cancel,
            offset: 0,
            error: None,
        }
    }

    pub(super) fn check_private_copy(&self) -> Result<(), ArchiveError> {
        use super::source::ReadSource as _;
        self.reader
            .prepared_spool()
            .ok_or(ArchiveError::SourceChanged)?
            .check_private_copy()
    }

    #[cfg(any(test, target_os = "macos"))]
    pub(super) fn verified_spool(&self) -> Option<&std::sync::Arc<super::source::Spool>> {
        if self.integrity == PreviewRangeIntegrity::Verified {
            self.reader.prepared_spool()
        } else {
            None
        }
    }

    pub(super) fn with_integrity(mut self, integrity: PreviewRangeIntegrity) -> Self {
        self.integrity = integrity;
        self
    }

    pub(super) fn with_origin(mut self, origin: Option<Origin>) -> Self {
        self.origin = origin;
        self
    }

    /// The range as a source that detection reads. Each read checks the
    /// archive, with `limits` and `cancel`.
    pub(super) fn into_source(
        self,
        identity: SourceIdentity,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Arc<dyn ReadSource> {
        Arc::new(RangeSource {
            range: self,
            identity,
            limits: limits.clone(),
            cancel: cancel.clone(),
        })
    }
}

#[derive(Debug)]
struct RangeSource {
    range: EntryPreviewRange,
    identity: SourceIdentity,
    limits: ArchiveLimits,
    cancel: CancellationToken,
}

impl ReadSource for RangeSource {
    fn len(&self) -> u64 {
        self.range.size()
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let count = self
            .len()
            .saturating_sub(offset)
            .min(buffer.len().min(RANGE_READ_BYTES) as u64) as usize;
        self.range
            .read_into(offset, &mut buffer[..count], &self.limits, &self.cancel)?;
        Ok(count)
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.range.read_into(0, &mut [], &self.limits, &self.cancel)
    }
}

/// A renderer's original-byte cursor. Call `finish` before publishing a
/// result so the source check also covers any bytes buffered by the decoder.
pub struct EntryPreviewReader<'a> {
    source: &'a EntryPreviewRange,
    limits: ArchiveLimits,
    cancel: &'a CancellationToken,
    offset: u64,
    error: Option<ArchiveError>,
}

impl EntryPreviewReader<'_> {
    /// Recover a typed source failure even if the decoder translated it into
    /// a format error, then check the source and cancellation one last time.
    pub fn finish(self) -> Result<(), ArchiveError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        self.source
            .read_into(self.offset, &mut [], &self.limits, self.cancel)
    }
}

impl Read for EntryPreviewReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Some(error) = &self.error {
            return Err(io::Error::other(error.clone()));
        }
        let length = self
            .source
            .size()
            .saturating_sub(self.offset)
            .min(buffer.len().min(RANGE_READ_BYTES) as u64) as usize;
        if let Err(error) = self.source.read_into(
            self.offset,
            &mut buffer[..length],
            &self.limits,
            self.cancel,
        ) {
            self.error = Some(error.clone());
            return Err(io::Error::other(error));
        }
        self.offset += length as u64;
        Ok(length)
    }
}

impl Seek for EntryPreviewReader<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.offset = match position {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(delta) => self.offset.checked_add_signed(delta),
            SeekFrom::End(delta) => self.source.size().checked_add_signed(delta),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid preview offset"))?;
        Ok(self.offset)
    }
}

fn decode_page_text(bytes: &[u8], page: std::ops::Range<usize>) -> (String, bool) {
    let mut text = String::with_capacity(page.len());
    let mut lossy = false;
    let mut offset = 0;
    for chunk in bytes.utf8_chunks() {
        let valid = chunk.valid();
        for (index, character) in valid.char_indices() {
            if page.contains(&(offset + index)) {
                text.push(character);
            }
        }
        offset += valid.len();
        let invalid = chunk.invalid();
        if !invalid.is_empty() && page.contains(&offset) {
            text.push(char::REPLACEMENT_CHARACTER);
            lossy = true;
        }
        offset += invalid.len();
    }
    (text, lossy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_at_every_byte_boundary_matches_whole_file_decoding() {
        let valid = "État\r\n中文🦀";
        let damaged = b"a\xe2\x82Z\x80\xff\xf0\x9f\xa6";
        for bytes in [valid.as_bytes(), damaged.as_slice()] {
            for split in 0..=bytes.len() {
                let left_end = (split + UTF8_CONTEXT).min(bytes.len());
                let (left, lossy_left) = decode_page_text(&bytes[..left_end], 0..split);
                let right_start = split.saturating_sub(UTF8_CONTEXT);
                let (right, lossy_right) = decode_page_text(
                    &bytes[right_start..],
                    split - right_start..bytes.len() - right_start,
                );
                assert_eq!(
                    left + &right,
                    String::from_utf8_lossy(bytes),
                    "page boundary at byte {split}",
                );
                assert_eq!(
                    lossy_left || lossy_right,
                    std::str::from_utf8(bytes).is_err()
                );
            }
        }
    }
}
