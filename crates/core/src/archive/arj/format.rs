//! The headers of ARJ. The layout, and which fields count under which
//! flags, are ported from unretro 0.3.0 (MIT OR Apache-2.0); see
//! `docs/reference/unretro-reuse.md`. That reader takes a file held in
//! memory; this one reads it in small pieces, within the limits of an open.

use std::io::{Read, Seek, SeekFrom};

use sha2::{Digest, Sha256};

use crate::archive::ArchiveError;
use crate::archive::provider::BudgetReader;

pub(super) const HEADER_ID: [u8; 2] = [0x60, 0xEA];
/// The largest basic header the format allows.
pub(super) const MAX_BASIC_HEADER: usize = 2600;
/// The fixed fields that every first header has. Newer programs add more.
pub(super) const MIN_FIRST_HEADER: usize = 30;
/// The identification and the size before a basic header, and its CRC-32
/// after it.
const AROUND: usize = 8;
/// More extended headers than any program writes for one file. A chain of
/// empty ones could otherwise fill the whole archive.
const MAX_EXTENDED_HEADERS: u32 = 4096;

pub(super) const FLAG_GARBLED: u8 = 0x01;
pub(super) const FLAG_VOLUME: u8 = 0x04;
pub(super) const FLAG_EXTFILE: u8 = 0x08;
/// The program that wrote the archive turned its separators into `/`.
pub(super) const FLAG_PATHSYM: u8 = 0x10;

pub(super) const TYPE_BINARY: u8 = 0;
pub(super) const TYPE_TEXT: u8 = 1;
pub(super) const TYPE_MAIN: u8 = 2;
pub(super) const TYPE_DIRECTORY: u8 = 3;
pub(super) const TYPE_VOLUME_LABEL: u8 = 4;
pub(super) const TYPE_CHAPTER_LABEL: u8 = 5;

pub(super) const HOST_MSDOS: u8 = 0;
pub(super) const HOST_UNIX: u8 = 2;
pub(super) const HOST_OS2: u8 = 5;
pub(super) const HOST_NEXT: u8 = 8;

fn le16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The basic header's body, between its size and its CRC-32.
#[derive(Debug)]
pub(super) struct Body {
    /// The first header: at least [`MIN_FIRST_HEADER`] bytes.
    fixed: Vec<u8>,
    pub name: Vec<u8>,
    pub comment: Vec<u8>,
}

impl Body {
    /// Take the body apart, or say what is wrong with it.
    fn parse(body: &[u8]) -> Result<Self, &'static str> {
        let first = first_header(body)?;
        let (fixed, strings) = body.split_at(first);
        let Some(end) = strings.iter().position(|&byte| byte == 0) else {
            return Err("has a name without an end");
        };
        let comment = strings[end + 1..]
            .split(|&byte| byte == 0)
            .next()
            .unwrap_or_default();
        Ok(Self {
            fixed: fixed.to_vec(),
            name: strings[..end].to_vec(),
            comment: comment.to_vec(),
        })
    }

    pub fn archiver_version(&self) -> u8 {
        self.fixed[1]
    }
    /// The version of ARJ that the archive or the file needs.
    pub fn needs_version(&self) -> u8 {
        self.fixed[2]
    }
    pub fn host(&self) -> u8 {
        self.fixed[3]
    }
    pub fn flags(&self) -> u8 {
        self.fixed[4]
    }
    /// The method of a file. The main header has the version of its
    /// security envelope here.
    pub fn method(&self) -> u8 {
        self.fixed[5]
    }
    pub fn file_type(&self) -> u8 {
        self.fixed[6]
    }
    /// The time of the file, or when the archive was made: the raw field,
    /// see [`Self::unix_times`].
    pub fn time(&self) -> u32 {
        le32(&self.fixed, 8)
    }
    /// Programs on Unix hosts store seconds since 1970 where the others
    /// store a DOS time and date.
    pub fn unix_times(&self) -> bool {
        matches!(self.host(), HOST_UNIX | HOST_NEXT)
    }
    pub fn packed(&self) -> u32 {
        le32(&self.fixed, 12)
    }
    pub fn size(&self) -> u32 {
        le32(&self.fixed, 16)
    }
    pub fn crc(&self) -> u32 {
        le32(&self.fixed, 20)
    }
    pub fn access_mode(&self) -> u16 {
        le16(&self.fixed, 26)
    }
    /// Where this piece of a file starts in the whole file. Zero for a file
    /// that is not split.
    pub fn start_position(&self) -> u32 {
        if self.flags() & FLAG_EXTFILE != 0 && self.fixed.len() >= MIN_FIRST_HEADER + 4 {
            le32(&self.fixed, MIN_FIRST_HEADER)
        } else {
            0
        }
    }

    /// The main header's modification time.
    pub fn archive_modified(&self) -> u32 {
        le32(&self.fixed, 12)
    }
    /// The offset and the length of the main header's security envelope.
    pub fn security_envelope(&self) -> Option<(u32, u16)> {
        let (at, length) = (le32(&self.fixed, 20), le16(&self.fixed, 26));
        (at != 0 && length != 0).then_some((at, length))
    }
    /// How garbled files are encrypted, from the main header.
    pub fn encryption_version(&self) -> u8 {
        self.fixed[28]
    }
    /// The last chapter, from the main header; zero without chapters.
    pub fn last_chapter(&self) -> u8 {
        self.fixed[29]
    }
}

/// The length of the first header of `body`, which starts with it.
fn first_header(body: &[u8]) -> Result<usize, &'static str> {
    let first = body.first().copied().map_or(0, usize::from);
    if first < MIN_FIRST_HEADER || first >= body.len() {
        return Err("has a first header of the wrong size");
    }
    Ok(first)
}

/// What the start of a file says about it being an ARJ archive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Start {
    /// A main header whose size and CRC-32 are right.
    Checked,
    /// A main header by its size, layout and type that goes on past the
    /// bytes given, so its CRC-32 is not compared yet.
    Longer,
    No,
}

/// Look for a main header in the first bytes of a file.
pub(super) fn start(prefix: &[u8]) -> Start {
    if prefix.len() < 4 + MIN_FIRST_HEADER || prefix[..2] != HEADER_ID {
        return Start::No;
    }
    let size = usize::from(le16(prefix, 2));
    let first = usize::from(prefix[4]);
    if size > MAX_BASIC_HEADER
        || first < MIN_FIRST_HEADER
        || first >= size
        || prefix[4 + 6] != TYPE_MAIN
    {
        return Start::No;
    }
    let rest = &prefix[4..];
    let Some(stored) = rest.get(size..size + 4) else {
        return Start::Longer;
    };
    if crc32fast::hash(&rest[..size]) == le32(stored, 0) && Body::parse(&rest[..size]).is_ok() {
        Start::Checked
    } else {
        Start::No
    }
}

pub(super) struct Header {
    pub at: u64,
    pub body: Body,
    /// Where the data after the header and its extended headers starts.
    pub end: u64,
    pub extended: u32,
}

pub(super) enum Next {
    Header(Header),
    /// The mark at the end of the archive, and where it ends.
    End(u64),
    /// No header that can be read is here, and why, after "the header at
    /// byte N".
    Damaged(&'static str),
}

/// Reads headers one after another. Small files lie close together, so one
/// read serves several headers.
pub(super) struct Headers<'a> {
    pub reader: &'a mut BudgetReader,
    /// Every header read goes into the fingerprint of the archive.
    pub hash: Sha256,
    held: Vec<u8>,
    held_at: u64,
}

const HELD: usize = 4096;

impl<'a> Headers<'a> {
    pub fn new(reader: &'a mut BudgetReader, hash: Sha256) -> Self {
        Self {
            reader,
            hash,
            held: Vec::new(),
            held_at: 0,
        }
    }

    /// The `count` bytes at `at`, or `None` when the source ends before.
    /// `count` is at most [`HELD`].
    fn bytes(&mut self, at: u64, count: usize) -> Result<Option<&[u8]>, ArchiveError> {
        let left = self.reader.len().saturating_sub(at);
        if left < count as u64 {
            return Ok(None);
        }
        let within = |held_at: u64, held: usize| {
            at.checked_sub(held_at)
                .and_then(|skip| usize::try_from(skip).ok())
                .filter(|skip| skip.checked_add(count).is_some_and(|end| end <= held))
        };
        let skip = match within(self.held_at, self.held.len()) {
            Some(skip) => skip,
            None => {
                let length = usize::try_from(left).unwrap_or(HELD).min(HELD).max(count);
                self.held.clear();
                self.held.resize(length, 0);
                self.held_at = at;
                self.reader.seek(SeekFrom::Start(at))?;
                if let Err(error) = self.reader.read_exact(&mut self.held) {
                    self.held.clear();
                    return Err(error.into());
                }
                0
            }
        };
        Ok(Some(&self.held[skip..skip + count]))
    }

    pub fn read(&mut self, at: u64) -> Result<Next, ArchiveError> {
        self.reader.check()?;
        let Some(head) = self.bytes(at, 4)? else {
            return Ok(Next::Damaged("is cut short"));
        };
        if head[..2] != HEADER_ID {
            return Ok(Next::Damaged("does not start with the ARJ signature"));
        }
        let size = usize::from(le16(head, 2));
        if size == 0 {
            return Ok(Next::End(at + 4));
        }
        if size > MAX_BASIC_HEADER {
            return Ok(Next::Damaged("is larger than the format allows"));
        }
        let Some(basic) = self.bytes(at, size + AROUND)? else {
            return Ok(Next::Damaged("is cut short"));
        };
        let body = &basic[4..4 + size];
        let crc = le32(basic, 4 + size);
        if crc32fast::hash(body) != crc {
            return Ok(Next::Damaged("does not match its CRC-32"));
        }
        let body = match Body::parse(body) {
            Ok(body) => body,
            Err(problem) => return Ok(Next::Damaged(problem)),
        };
        self.hash.update(at.to_le_bytes());
        self.hash.update(crc.to_le_bytes());
        let mut end = at + (size + AROUND) as u64;
        let mut extended = 0;
        loop {
            self.reader.check()?;
            let Some(length) = self.bytes(end, 2)? else {
                return Ok(Next::Damaged("is cut short"));
            };
            let length = le16(length, 0);
            end += 2;
            if length == 0 {
                break;
            }
            extended += 1;
            if extended > MAX_EXTENDED_HEADERS {
                return Ok(Next::Damaged("has too many extended headers"));
            }
            // The data and its CRC-32.
            end += u64::from(length) + 4;
        }
        Ok(Next::Header(Header {
            at,
            body,
            end,
            extended,
        }))
    }
}
