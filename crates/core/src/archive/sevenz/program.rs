//! A 7z archive after a program, as in a self-extracting archive (#120).
//!
//! The archive counts only where its structure checks out: its start
//! header matches its CRC, and its next header lies within the file, starts
//! as a header does and matches its own CRC. The 7z signature alone never
//! counts, so a program that holds it as a constant, as every 7z reader
//! does, stays a program. The search starts where the program ends, as the
//! headers of a Windows, Linux (#1084) or macOS program say: an archive
//! inside it, such as one in a resource, is part of the program. It reaches
//! 64 KiB further, past the configuration another self-extractor may put
//! first, so detecting an installer with a large overlay reads little of it.
//! A program whose headers are damaged is not searched.

use std::fs::File;
use std::time::Instant;

use super::super::provider::BudgetReader;
use super::super::source::{SourceWindow, read_file_at};
use super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, OpenPhase, OpenProgress, OpenProgressSink,
    program,
};

const SIGNATURE: [u8; 6] = arcforge_sfx::payload::SIGNATURE;
const SIGNATURE_HEADER: u64 = arcforge_sfx::payload::SIGNATURE_HEADER;
/// How far after the program's end the archive may start: right after
/// it, as ArcForge and 7-Zip write it, or after a short configuration.
pub(super) const SCAN_LIMIT: u64 = 64 * 1024;
/// How many places that hold the signature are tried, in order.
const CANDIDATES: usize = 32;
const CHUNK: usize = 64 * 1024;
/// A search that reads more than this reports Detecting.
const REPORTED: u64 = 1 << 20;
/// The first byte of a plain header and of an encoded one.
const HEADER: u8 = 0x01;
const ENCODED_HEADER: u8 = 0x17;

/// Reads of one search, bounded by the limits of the open.
pub(super) struct Search<'a> {
    file: &'a File,
    length: u64,
    limits: &'a ArchiveLimits,
    cancel: &'a CancellationToken,
    progress: &'a OpenProgressSink,
    deadline: Option<Instant>,
    /// Bytes read so far.
    pub(super) read: u64,
}

impl<'a> Search<'a> {
    pub(super) fn new(
        file: &'a File,
        limits: &'a ArchiveLimits,
        cancel: &'a CancellationToken,
        progress: &'a OpenProgressSink,
    ) -> Result<Self, ArchiveError> {
        Ok(Self {
            length: file.metadata()?.len(),
            file,
            limits,
            cancel,
            progress,
            deadline: limits.deadline(Instant::now()),
            read: 0,
        })
    }

    /// Fill `buffer` from `offset`; `false` when the file ends first.
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> Result<bool, ArchiveError> {
        if buffer.len() as u64 > self.length.saturating_sub(offset) {
            return Ok(false);
        }
        let mut done = 0;
        while done < buffer.len() {
            self.cancel.check()?;
            if self.deadline.is_some_and(|end| Instant::now() >= end) {
                return Err(ArchiveError::LimitExceeded(
                    "the search for a 7z archive after a program".into(),
                ));
            }
            let want = (buffer.len() - done).min(CHUNK);
            if self.read.saturating_add(want as u64) > self.limits.max_read_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "bytes read searching for a 7z archive after a program".into(),
                ));
            }
            let count = read_file_at(
                self.file,
                self.length,
                offset + done as u64,
                &mut buffer[done..done + want],
            )?;
            if count == 0 {
                return Err(ArchiveError::SourceChanged);
            }
            done += count;
            self.read += count as u64;
            if self.read > REPORTED {
                self.progress
                    .report(OpenProgress::bytes(OpenPhase::Detecting, self.read, None));
            }
        }
        Ok(true)
    }

    /// Where the program at the start of the file ends, as its headers say;
    /// `None` when they cannot tell.
    fn program_end(&mut self) -> Result<Option<u64>, ArchiveError> {
        let mut head = vec![
            0;
            usize::try_from(self.length)
                .map_or(arcforge_sfx::pe::HEAD_BYTES, |length| {
                    length.min(arcforge_sfx::pe::HEAD_BYTES)
                })
        ];
        if !self.read_at(0, &mut head)? {
            return Ok(None);
        }
        if !head.starts_with(b"MZ") {
            let mut reader = BudgetReader::windowed(
                self.file.try_clone()?,
                SourceWindow::whole(self.length),
                None,
                self.limits,
                self.cancel,
            );
            let end = program::end_of_object(&mut reader)?;
            self.read += reader.bytes_read();
            return Ok(end);
        }
        Ok(arcforge_sfx::pe::parse(&head, self.length)
            .ok()
            .map(|image| image.end))
    }

    /// Whether a 7z archive starts at `start` and checks out.
    pub(super) fn checks_out(&mut self, start: u64) -> Result<bool, ArchiveError> {
        let mut header = [0; SIGNATURE_HEADER as usize];
        if !self.read_at(start, &mut header)? {
            return Ok(false);
        }
        let Ok(length) = arcforge_sfx::payload::archive_length(&header) else {
            return Ok(false);
        };
        let offset = u64::from_le_bytes(header[12..20].try_into().expect("eight bytes"));
        let size = u64::from_le_bytes(header[20..28].try_into().expect("eight bytes"));
        let crc = u32::from_le_bytes(header[28..32].try_into().expect("four bytes"));
        if start
            .checked_add(length)
            .is_none_or(|end| end > self.length)
        {
            return Ok(false);
        }
        let mut at = start + SIGNATURE_HEADER + offset;
        let end = at + size;
        let mut hasher = crc32fast::Hasher::new();
        let mut buffer = vec![0; CHUNK.min(usize::try_from(size).unwrap_or(CHUNK))];
        let mut first = true;
        while at < end {
            let take = buffer.len().min(usize::try_from(end - at).unwrap_or(CHUNK));
            if !self.read_at(at, &mut buffer[..take])? {
                return Ok(false);
            }
            if first && ![HEADER, ENCODED_HEADER].contains(&buffer[0]) {
                return Ok(false);
            }
            first = false;
            hasher.update(&buffer[..take]);
            at += take as u64;
        }
        Ok(hasher.finalize() == crc)
    }

    /// The first place after the program where a 7z archive checks out,
    /// within [`SCAN_LIMIT`] bytes of the program's end.
    pub(super) fn locate(&mut self) -> Result<Option<u64>, ArchiveError> {
        let Some(from) = self.program_end()? else {
            return Ok(None);
        };
        let until = self.length.min(from.saturating_add(SCAN_LIMIT));
        let mut tried = 0;
        let mut chunk = vec![0; CHUNK + SIGNATURE.len() - 1];
        let mut at = from;
        while at < until {
            // Chunks overlap by the signature's length less one, so a
            // signature across two of them is seen once.
            let take = usize::try_from(self.length - at)
                .unwrap_or(chunk.len())
                .min(chunk.len());
            if !self.read_at(at, &mut chunk[..take])? {
                return Err(ArchiveError::SourceChanged);
            }
            let scanned = &chunk[..take];
            let mut index = 0;
            while let Some(found) = scanned[index..]
                .windows(SIGNATURE.len())
                .position(|window| window == SIGNATURE)
            {
                let start = at + (index + found) as u64;
                if start >= until {
                    break;
                }
                if self.checks_out(start)? {
                    self.finish();
                    return Ok(Some(start));
                }
                tried += 1;
                if tried == CANDIDATES {
                    self.finish();
                    return Ok(None);
                }
                index += found + 1;
            }
            at += CHUNK as u64;
        }
        self.finish();
        Ok(None)
    }

    fn finish(&self) {
        if self.read > REPORTED {
            self.progress
                .finish(OpenProgress::bytes(OpenPhase::Detecting, self.read, None));
        }
    }
}
