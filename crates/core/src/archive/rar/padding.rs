//! Archives with padding behind their last header.
//!
//! RAR 1.3 to 2.5 write nothing that says where an archive ends: it ends with
//! its file. When zero bytes or Ctrl-Z characters fill the last block of a
//! disk or of a transfer, rars takes them for a header that is cut off or
//! damaged. The archive is complete all the same, so it is read again without
//! them. Later versions write an end header, and nothing behind it counts.
//! Where it is missing there, the end of the archive is lost. The same holds
//! for zeros in place of the first file.

use std::io::{self, Read, Seek, SeekFrom};

use rars::{Archive, ArchiveReadOptions, ArchiveReader, ErrorKind};

use super::{SIGNATURE_RAR13, SIGNATURE_RAR15};
use crate::archive::stream::is_padding;

/// The largest part of a header that says how long the header and its data
/// are.
const HEAD: usize = 36;
const MAIN_HEAD: u8 = 0x73;
const FILE_HEAD: u8 = 0x74;
const SERVICE_HEAD: u8 = 0x7a;
const END_HEAD: u8 = 0x7b;
/// What a file of the first version with an end header needs to be read.
const WITH_END_HEAD: u8 = 29;

/// Parse the archive that each call of `reader` gives a new reader of.
///
/// The headers are read without the password first. Only when they are
/// encrypted, and a password was given, are they read again with it: rars
/// checks every encrypted file's password check value while it parses with
/// a password, so a password given for the files alone would otherwise
/// refuse the whole archive when one file has another password.
pub(super) fn parse<R: Read + Seek + Send + 'static>(
    reader: impl Fn() -> R,
    options: ArchiveReadOptions<'_>,
) -> Result<Archive, rars::Error> {
    let until = |end| {
        let reader = || Until {
            inner: reader(),
            end,
            position: None,
        };
        let mut plain = options;
        plain.password = None;
        match ArchiveReader::read_reader_with_options(reader(), plain) {
            Err(error)
                if error.kind() == ErrorKind::PasswordRequired && options.password.is_some() =>
            {
                ArchiveReader::read_reader_with_options(reader(), options)
            }
            result => result,
        }
    };
    let whole =
        |archive: &Archive| archive.truncation().is_none() && archive.header_damage().is_empty();
    let result = until(None);
    let ends_badly = match &result {
        Ok(archive) => !whole(archive),
        Err(error) => matches!(
            error.kind(),
            ErrorKind::InvalidArchive
                | ErrorKind::UnsupportedFormat
                | ErrorKind::UnsupportedFeature
                | ErrorKind::ChecksumMismatch
        ),
    };
    if ends_badly
        && let Ok(Some(end)) = end_before_padding(&mut reader(), &|| {
            options
                .cancellation
                .is_some_and(|token| token.is_cancelled())
        })
        && let Ok(archive) = until(Some(end))
        && whole(&archive)
    {
        return Ok(archive);
    }
    result
}

/// Where the last header or its data ends in an archive without an end
/// header, when nothing but padding follows.
fn end_before_padding(
    reader: &mut (impl Read + Seek),
    canceled: &dyn Fn() -> bool,
) -> io::Result<Option<u64>> {
    let mut head = [0; HEAD];
    let read = read_at(reader, 0, &mut head)?;
    let old = head.starts_with(SIGNATURE_RAR13);
    let mut at = if old {
        u64::from(le16(&head[4..]))
    } else if head.starts_with(SIGNATURE_RAR15) {
        SIGNATURE_RAR15.len() as u64
    } else {
        return Ok(None);
    };
    if at < 7 || read < 7 {
        return Ok(None);
    }
    let mut files = false;
    loop {
        if canceled() {
            return Ok(None);
        }
        head = [0; HEAD];
        let read = read_at(reader, at, &mut head)?;
        if read == 0 {
            return Ok(None);
        }
        if head[..read].iter().all(|&byte| is_padding(byte)) {
            return Ok((files && only_padding(reader, canceled)?).then_some(at));
        }
        let file = old || head[2] == FILE_HEAD;
        if file && !old && head[24] >= WITH_END_HEAD {
            return Ok(None);
        }
        files |= file;
        let length = if old {
            old_length(&head)
        } else {
            length(&head)
        };
        let Some(next) = length.and_then(|length| at.checked_add(length)) else {
            return Ok(None);
        };
        at = next;
    }
}

/// The length of a RAR 1.3 file header with its data.
fn old_length(head: &[u8; HEAD]) -> Option<u64> {
    let header = le16(&head[10..]);
    (header >= 21).then(|| u64::from(header) + u64::from(le32(head)))
}

/// The length of a RAR 1.5 to 4 header with its data. None for the end
/// header, and where the headers after it are encrypted.
fn length(head: &[u8; HEAD]) -> Option<u64> {
    let (kind, flags, header) = (head[2], le16(&head[3..]), le16(&head[5..]));
    let file = matches!(kind, FILE_HEAD | SERVICE_HEAD);
    if header < 7
        || !(MAIN_HEAD..END_HEAD).contains(&kind)
        || kind == MAIN_HEAD && flags & 0x80 != 0
    {
        return None;
    }
    let mut data = 0;
    if file || flags & 0x8000 != 0 {
        data = u64::from(le32(&head[7..]));
    }
    if file && flags & 0x100 != 0 {
        data |= u64::from(le32(&head[32..])) << 32;
    }
    data.checked_add(u64::from(header))
}

/// Whether the rest of `reader` is padding.
fn only_padding(reader: &mut impl Read, canceled: &dyn Fn() -> bool) -> io::Result<bool> {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        if canceled() {
            return Ok(false);
        }
        let read = match reader.read(&mut buffer) {
            Ok(0) => return Ok(true),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if !buffer[..read].iter().all(|&byte| is_padding(byte)) {
            return Ok(false);
        }
    }
}

fn read_at(reader: &mut (impl Read + Seek), at: u64, buffer: &mut [u8]) -> io::Result<usize> {
    reader.seek(SeekFrom::Start(at))?;
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

fn le16(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn le32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// A reader that ends at `end`, or where the reader in it does.
struct Until<R> {
    inner: R,
    end: Option<u64>,
    position: Option<u64>,
}

impl<R: Read + Seek> Read for Until<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let Some(end) = self.end else {
            return self.inner.read(buffer);
        };
        let at = match self.position {
            Some(at) => at,
            None => self.inner.stream_position()?,
        };
        let left = usize::try_from(end.saturating_sub(at)).unwrap_or(usize::MAX);
        let length = buffer.len().min(left);
        let read = self.inner.read(&mut buffer[..length])?;
        self.position = Some(at + read as u64);
        Ok(read)
    }
}

impl<R: Read + Seek> Seek for Until<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let to = match (to, self.end) {
            (SeekFrom::End(by), Some(end)) => {
                SeekFrom::Start(end.checked_add_signed(by).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "seek before the start of the archive",
                    )
                })?)
            }
            (to, _) => to,
        };
        let at = self.inner.seek(to)?;
        self.position = Some(at);
        Ok(at)
    }
}
